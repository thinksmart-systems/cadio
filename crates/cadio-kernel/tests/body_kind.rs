//! A body states what it is, and the check reads the contract it states.
//!
//! The same topology is a closed solid, an open sheet, or a bare wire, and each says something different
//! about whether an edge may be used once or twice and whether a face has to be there at all
//! (docs/adr/0038). These tests are the two-sided reading of every verdict: the body that must pass, and
//! the one edit that makes it fail by name.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_kernel::pcurve;
use cadio_kernel::validate::{ValidationError, validate};
use cadio_model::{
    Axis, Body, BodyKind, Coedge, CurveDef, Edge, EntityId, Face, Loop, PCurve, Point3, Sense,
    Shell, SurfaceDef, Tolerance, Vector3, Vertex,
};

fn flat_plane() -> SurfaceDef {
    SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    }
}

/// A sheet in the plane `z = 0` with the given corners, and the given faces as loops of corner indices.
///
/// Two faces that name the same pair of corners share **one** edge, walked in whichever sense their loop
/// runs it: a sheet is stitched, and a sheet whose two halves minted their own rims is not the shape this
/// test is about.
fn sheet_of(corners: &[Point3], faces: &[&[usize]]) -> Body {
    let vertices: Vec<Vertex> = corners
        .iter()
        .enumerate()
        .map(|(at, point)| Vertex {
            id: EntityId::new(at as u64 + 1),
            point: *point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut edges: Vec<Edge> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut shared: BTreeMap<(usize, usize), EntityId> = BTreeMap::new();
    let mut built: Vec<Face> = Vec::new();

    for (at, loop_) in faces.iter().enumerate() {
        let mut coedges = Vec::new();
        for (step, corner) in loop_.iter().enumerate() {
            let next = loop_[(step + 1) % loop_.len()];
            let (low, high) = if corner < &next {
                (*corner, next)
            } else {
                (next, *corner)
            };
            let edge = match shared.get(&(low, high)) {
                Some(id) => *id,
                None => {
                    curves.push(CurveDef::line(corners[low], corners[high]));
                    let id = EntityId::new(100 + edges.len() as u64);
                    edges.push(Edge {
                        id,
                        curve: cadio_model::CurveRef(curves.len() - 1),
                        vertices: [vertices[low].id, vertices[high].id],
                        tolerance: Tolerance::default(),
                    });
                    shared.insert((low, high), id);
                    id
                }
            };
            coedges.push(Coedge {
                edge,
                sense: if low == *corner {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: None,
            });
        }
        built.push(Face {
            id: EntityId::new(200 + at as u64),
            surface: cadio_model::SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: Tolerance::default(),
        });
    }

    Body {
        id: EntityId::new(0),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(built)],
        edges,
        vertices,
        surfaces: vec![flat_plane()],
        curves,
        tolerance: Tolerance::default(),
    }
}

/// A wire running through `corners` in order, joined end to end and closed back to the first when asked.
fn wire_of(corners: &[Point3], closed: bool) -> Body {
    let count = if closed {
        corners.len()
    } else {
        corners.len() - 1
    };
    let vertices: Vec<Vertex> = corners
        .iter()
        .enumerate()
        .map(|(at, point)| Vertex {
            id: EntityId::new(at as u64 + 1),
            point: *point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut edges = Vec::new();
    let mut curves = Vec::new();
    for at in 0..count {
        let next = (at + 1) % corners.len();
        curves.push(CurveDef::line(corners[at], corners[next]));
        edges.push(Edge {
            id: EntityId::new(100 + at as u64),
            curve: cadio_model::CurveRef(at),
            vertices: [vertices[at].id, vertices[next].id],
            tolerance: Tolerance::default(),
        });
    }
    Body {
        id: EntityId::new(0),
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        edges,
        vertices,
        surfaces: Vec::new(),
        curves,
        tolerance: Tolerance::default(),
    }
}

fn square() -> Vec<Point3> {
    vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ]
}

#[test]
fn a_sheet_with_a_free_rim_passes_and_the_same_faces_as_a_solid_are_refused() {
    let single = sheet_of(&square(), &[&[0, 1, 2, 3]]);
    assert_eq!(
        validate(&single),
        Ok(()),
        "a trimmed sheet is open at four rims"
    );

    // Two quads sharing one interior edge: used once each way, and four rim edges used once.
    let stitched = sheet_of(
        &[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(2.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ],
        &[&[0, 1, 4, 5], &[1, 2, 3, 4]],
    );
    assert_eq!(validate(&stitched), Ok(()), "a sheet may be stitched");

    // The same faces under the solid contract: an edge used once is a hole in a closed shell.
    let mut as_solid = stitched.clone();
    as_solid.kind = BodyKind::Solid;
    assert_eq!(
        validate(&as_solid),
        Err(ValidationError::EdgeUse),
        "a sheet's free rim is not a solid's edge"
    );
}

#[test]
fn a_sheet_whose_edge_is_over_used_is_refused() {
    let corners = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 1.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ];
    // Three faces on one rim: the edge is used three times, which no surface does.
    let thrice = sheet_of(&corners, &[&[0, 1, 4, 5], &[1, 2, 3, 4], &[0, 1, 4, 5]]);
    assert_eq!(
        validate(&thrice),
        Err(ValidationError::EdgeUse),
        "an edge used three times"
    );

    // Two faces on one rim, both walking it the same way: the second face is inside out relative to
    // the first, and there is no material between them to be on the other side of.
    let same_way = sheet_of(&corners, &[&[0, 1, 4, 5], &[1, 4, 3, 2]]);
    assert_eq!(
        validate(&same_way),
        Err(ValidationError::EdgeUse),
        "an edge used twice in one sense"
    );
}

#[test]
fn every_solid_edge_must_be_walked_once_in_each_sense() {
    // Duplicate the entire face so each edge has two uses; count alone is not enough.
    let mut doubled = sheet_of(&square(), &[&[0, 1, 2, 3], &[0, 1, 2, 3]]);
    doubled.kind = BodyKind::Solid;
    let error = validate(&doubled).expect_err("same-sense coedges do not enclose a solid");
    assert_eq!(error, ValidationError::EdgeUse);
    assert_eq!(error.check(), "edge use");
}

#[test]
fn a_sheet_whose_pcurve_disagrees_with_its_edge_is_refused() {
    let mut sheet = sheet_of(&square(), &[&[0, 1, 2, 3]]);
    let surface = sheet.surfaces[0].clone();
    let edge = sheet.edges[0].clone();
    let curve = sheet.curves[edge.curve.0].clone();
    let stated =
        pcurve::curve_on(&surface, &curve).expect("a line on a plane is a line in its parameters");

    sheet.shells[0].faces[0].loops[0].coedges[0].pcurve = Some(stated.clone());
    assert_eq!(
        validate(&sheet),
        Ok(()),
        "a pcurve that describes the rim is a sheet's own statement"
    );

    // The same rim stated half a millimetre away from where the edge runs it.
    let mut wrong = stated;
    match &mut wrong {
        PCurve::Line2 { from, to } => {
            from.x += 0.5;
            to.x += 0.5;
        }
        other => panic!("a line on a plane is stated as Line2, not {other:?}"),
    }
    sheet.shells[0].faces[0].loops[0].coedges[0].pcurve = Some(wrong);
    assert_eq!(
        validate(&sheet),
        Err(ValidationError::Sync3d2d),
        "a pcurve and its edge are one run"
    );
}

#[test]
fn a_wire_has_edges_and_no_faces() {
    let open = wire_of(
        &[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
        ],
        false,
    );
    assert_eq!(validate(&open), Ok(()), "two edges end to end are a wire");

    let closed = wire_of(&square(), true);
    assert_eq!(validate(&closed), Ok(()), "a wire may close on itself");

    // A corner off its own curve: the wire would be read one way by its edges and another by its corners.
    let mut drifted = open.clone();
    drifted.vertices[1].point.y += 0.5;
    assert_eq!(
        validate(&drifted),
        Err(ValidationError::VertexOffCurve),
        "a wire's corner stands on its edge's curve"
    );

    let mut empty = wire_of(
        &[Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)],
        false,
    );
    empty.edges.clear();
    empty.curves.clear();
    assert_eq!(
        validate(&empty),
        Err(ValidationError::EmptyWire),
        "a wire with no edge has no geometry"
    );

    let mut carrying = sheet_of(&square(), &[&[0, 1, 2, 3]]);
    carrying.kind = BodyKind::Wire;
    assert_eq!(
        validate(&carrying),
        Err(ValidationError::UnexpectedFaceInWire),
        "a wire owns no face"
    );
}

#[test]
fn a_wires_circle_may_use_one_vertex_but_distinct_vertices_cannot_coincide() {
    let origin = Point3::new(0.0, 0.0, 0.0);
    let circle = CurveDef::circle(origin, Vector3::new(0.0, 0.0, 1.0), 1.0);
    let mut wire = wire_of(&[circle.point_at(0.0), circle.point_at(0.5)], false);
    wire.curves[0] = circle;
    let corner = wire.vertices[0].point;

    wire.vertices[1].point = corner;
    assert_eq!(validate(&wire), Err(ValidationError::DegenerateEdge));

    wire.edges[0].vertices[1] = wire.vertices[0].id;
    wire.vertices.pop();
    assert_eq!(validate(&wire), Ok(()));
}

#[test]
fn a_wire_whose_corner_is_pinned_more_tightly_than_its_edge_is_refused() {
    let mut wire = wire_of(
        &[Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)],
        false,
    );
    assert_eq!(validate(&wire), Ok(()), "an open wire of one edge");

    // A corner could not hold the end of a curve it is pinned tighter than. A wire has no face, so this half
    // of the order is read from the edge list rather than from a loop.
    wire.vertices[1].tolerance = Tolerance::for_scale(0.001);
    assert!(
        wire.vertices[1].tolerance.linear() < wire.edges[0].tolerance.linear(),
        "the corner is tighter than its edge: {} against {}",
        wire.vertices[1].tolerance.linear(),
        wire.edges[0].tolerance.linear()
    );
    assert_eq!(
        validate(&wire),
        Err(ValidationError::ToleranceOrder),
        "a wire's corner is pinned no more tightly than its edge"
    );
}

#[test]
fn placing_a_body_keeps_the_kind_it_states() {
    for body in [
        sheet_of(&square(), &[&[0, 1, 2, 3]]),
        wire_of(&square(), true),
    ] {
        let kind = body.kind;
        assert_ne!(kind, BodyKind::Solid, "the kinds this test is about");

        let moved = body.translated([3.0, -2.0, 1.0]);
        assert_eq!(moved.kind, kind, "moving a body does not change what it is");
        assert_eq!(validate(&moved), Ok(()), "and it is still valid there");

        let turned = body.rotated_about(Axis::Z, 90.0);
        assert_eq!(turned.kind, kind, "nor does turning it");
        assert_eq!(validate(&turned), Ok(()), "and it is still valid turned");
    }
}

#[test]
fn a_body_written_before_the_kind_existed_reads_as_a_solid() {
    let body = sheet_of(&square(), &[&[0, 1, 2, 3]]);
    let mut value = serde_json::to_value(&body).expect("a body is JSON");
    let object = value.as_object_mut().expect("a body is an object");
    object.remove("kind");
    assert!(
        !object.contains_key("kind"),
        "the field is gone, which is what a body written before ADR 0038 looks like"
    );

    let legacy: Body = serde_json::from_value(value).expect("a body without a kind still loads");
    assert_eq!(
        legacy.kind,
        BodyKind::Solid,
        "every body built before this field was a solid"
    );

    // And a stated kind round-trips rather than being flattened back to the default.
    let mut stated = body;
    stated.kind = BodyKind::Sheet;
    let round_tripped: Body =
        serde_json::from_str(&serde_json::to_string(&stated).expect("a body is JSON"))
            .expect("a stated kind loads");
    assert_eq!(round_tripped.kind, BodyKind::Sheet);
}

/// Three planar faces meeting along one shared T-junction edge `(0,0,0) -> (1,0,0)`.
fn non_manifold_t_junction() -> Body {
    let corners = [
        Point3::new(0.0, 0.0, 0.0),  // 0
        Point3::new(1.0, 0.0, 0.0),  // 1
        Point3::new(1.0, 1.0, 0.0),  // 2
        Point3::new(0.0, 1.0, 0.0),  // 3
        Point3::new(0.0, -1.0, 0.0), // 4
        Point3::new(1.0, -1.0, 0.0), // 5
        Point3::new(1.0, 0.0, 1.0),  // 6
        Point3::new(0.0, 0.0, 1.0),  // 7
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .enumerate()
        .map(|(at, point)| Vertex {
            id: EntityId::new(at as u64 + 1),
            point: *point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let surfaces = vec![
        flat_plane(),
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 1.0, 0.0),
        },
    ];
    let mut edges = Vec::new();
    let mut curves = Vec::new();
    let mut shared: BTreeMap<(usize, usize), EntityId> = BTreeMap::new();
    let mut built = Vec::new();

    let spec: [(&[usize], usize); 3] = [(&[0, 1, 2, 3], 0), (&[0, 4, 5, 1], 0), (&[0, 1, 6, 7], 1)];
    for (at, (loop_, surf_idx)) in spec.iter().enumerate() {
        let mut coedges = Vec::new();
        for (step, &corner) in loop_.iter().enumerate() {
            let next = loop_[(step + 1) % loop_.len()];
            let (low, high) = if corner < next {
                (corner, next)
            } else {
                (next, corner)
            };
            let edge = match shared.get(&(low, high)) {
                Some(&id) => id,
                None => {
                    curves.push(CurveDef::line(corners[low], corners[high]));
                    let id = EntityId::new(100 + edges.len() as u64);
                    edges.push(Edge {
                        id,
                        curve: cadio_model::CurveRef(curves.len() - 1),
                        vertices: [vertices[low].id, vertices[high].id],
                        tolerance: Tolerance::default(),
                    });
                    shared.insert((low, high), id);
                    id
                }
            };
            coedges.push(Coedge {
                edge,
                sense: if low == corner {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: None,
            });
        }
        built.push(Face {
            id: EntityId::new(200 + at as u64),
            surface: cadio_model::SurfaceRef(*surf_idx),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: Tolerance::default(),
        });
    }

    Body {
        id: EntityId::new(0),
        kind: BodyKind::NonManifold,
        sweep: None,
        shells: vec![Shell::new(built)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_non_manifold_t_junction_passes_and_still_enforces_loops_and_tolerances() {
    let t_junction = non_manifold_t_junction();
    assert_eq!(validate(&t_junction), Ok(()));

    let mut as_sheet = t_junction.clone();
    as_sheet.kind = BodyKind::Sheet;
    assert_eq!(validate(&as_sheet), Err(ValidationError::EdgeUse));

    let mut as_solid = t_junction.clone();
    as_solid.kind = BodyKind::Solid;
    assert_eq!(validate(&as_solid), Err(ValidationError::EdgeUse));

    // Open loop is still rejected.
    let mut open_loop = t_junction.clone();
    open_loop.shells[0].faces[0].loops[0].coedges[0].sense = Sense::Reversed;
    assert_eq!(validate(&open_loop), Err(ValidationError::OpenLoop));

    // Bad coedge (curve off surface) is still rejected.
    let mut off_surface = t_junction.clone();
    off_surface.surfaces[1] = SurfaceDef::Plane {
        origin: Point3::new(0.0, 5.0, 0.0),
        normal: Vector3::new(0.0, 1.0, 0.0),
    };
    assert_eq!(
        validate(&off_surface),
        Err(ValidationError::CurveOffSurface)
    );

    // Bad tolerance order is still rejected.
    let mut bad_tol = t_junction.clone();
    bad_tol.vertices[0].tolerance = Tolerance::for_scale(0.001);
    assert_eq!(validate(&bad_tol), Err(ValidationError::ToleranceOrder));

    // Empty shell is still rejected.
    let mut empty = t_junction;
    empty.shells.clear();
    assert_eq!(validate(&empty), Err(ValidationError::EmptyShell));
}
