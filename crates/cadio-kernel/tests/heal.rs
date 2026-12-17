//! Healing repairs what the options allow and says what it could not: an unsewn body sews into a
//! closed one, a gap inside the sew tolerance is welded and its widening reported, a gap outside it
//! is left alone, and a body the passes can fix satisfies `validate`.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;

use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::validate::{ValidationError, validate};
use cadio_kernel::{Limit, extrude};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, PCurve, Point2, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, TopologyChange, TopologyJournal,
    Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// A box: six planar faces, twelve edges and eight corners.
fn box_body() -> Body {
    extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

/// A cylinder: a wall of one arc and two circular caps.
fn cylinder_body() -> Body {
    extrude(
        &Profile::circle(3.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// A ball: two hemispheres that share the seam's four quarter arcs, each walked one way by each half.
fn ball_body() -> Body {
    let radius = 5.0;
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<CurveDef> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges: Vec<Edge> = (0..4usize)
        .map(|step| Edge {
            id: id(20 + step as u64),
            curve: CurveRef(step),
            vertices: [id(10 + step as u64), id(10 + ((step + 1) % 4) as u64)],
            tolerance: Tolerance::default(),
        })
        .collect();
    let vertices: Vec<Vertex> = (0..4usize)
        .map(|step| Vertex {
            id: id(10 + step as u64),
            // The arc's own basis: `u` is the normal's cross with x, so angle zero is `+y`.
            point: Point3::new(
                -radius * (step as f64 * quarter).sin(),
                radius * (step as f64 * quarter).cos(),
                0.0,
            ),
            tolerance: Tolerance::default(),
        })
        .collect();
    // A loop that runs its edges backwards runs them in the opposite order too: the chain is
    // the order, not a hint (docs/adr/0037).
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4u64)
            .map(|step| match sense {
                Sense::Forward => step,
                Sense::Reversed => 3 - step,
            })
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20 + step),
                sense,
            })
            .collect(),
    };
    Body {
        kind: BodyKind::Solid,
        id: id(5),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    domain: None,
                    id: id(3),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: id(4),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Reversed)],
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves,
        tolerance: Tolerance::default(),
    }
}

fn next_id(body: &Body) -> u64 {
    1 + body
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(body.edges.iter().map(|edge| edge.id.value()))
        .chain(
            body.shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .map(|face| face.id.value()),
        )
        .chain(std::iter::once(body.id.value()))
        .max()
        .unwrap_or(0)
}

/// Unsew a body the way an importer may hand one over: every face keeps its own edges and corners,
/// so no rim is shared and `validate` fails with `EdgeUse`.
fn unsew(body: &Body) -> Body {
    let mut loose = body.clone();
    let mut next = next_id(body);
    let mut vertices = loose.vertices.clone();
    let mut edges = Vec::new();
    for shell in &mut loose.shells {
        for face in &mut shell.faces {
            let mut copies: BTreeMap<EntityId, EntityId> = BTreeMap::new();
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    let original = body.edge(coedge.edge).expect("an edge").clone();
                    let mut endpoints = original.vertices;
                    for endpoint in &mut endpoints {
                        let copy = match copies.get(endpoint) {
                            Some(found) => *found,
                            None => {
                                let vertex = body.vertex(*endpoint).expect("a vertex");
                                next += 1;
                                let copy = EntityId::new(next);
                                vertices.push(Vertex {
                                    id: copy,
                                    point: vertex.point,
                                    tolerance: vertex.tolerance,
                                });
                                copies.insert(*endpoint, copy);
                                copy
                            }
                        };
                        *endpoint = copy;
                    }
                    next += 1;
                    let copy = EntityId::new(next);
                    edges.push(Edge {
                        id: copy,
                        curve: original.curve,
                        vertices: endpoints,
                        tolerance: original.tolerance,
                    });
                    coedge.edge = copy;
                }
            }
        }
    }
    loose.vertices = vertices;
    loose.edges = edges;
    loose
}

fn translated(curve: &CurveDef, delta: Vector3) -> CurveDef {
    match *curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => CurveDef::Line {
            origin: origin + delta,
            direction,
            length,
        },
        _ => panic!("the test shifts only straight edges"),
    }
}

/// Move one face's own boundary — its corners and the curves of its edges — without moving its surface,
/// which is the shape a small import gap takes.
fn shift_face(body: &mut Body, index: usize, delta: Vector3) {
    let mut edges: Vec<EntityId> = Vec::new();
    for loop_ in &body.shells[0].faces[index].loops {
        for coedge in &loop_.coedges {
            if !edges.contains(&coedge.edge) {
                edges.push(coedge.edge);
            }
        }
    }
    let mut vertices: Vec<EntityId> = Vec::new();
    for edge in &edges {
        let found = body.edge(*edge).expect("an edge").clone();
        for vertex in found.vertices {
            if !vertices.contains(&vertex) {
                vertices.push(vertex);
            }
        }
        let curve = body.curves[found.curve.0].clone();
        body.curves.push(translated(&curve, delta));
        let at = body.curves.len() - 1;
        body.edges
            .iter_mut()
            .find(|candidate| candidate.id == *edge)
            .expect("an edge")
            .curve = CurveRef(at);
    }
    for edge in vertices {
        let moved = body.vertex(edge).expect("a vertex").point + delta;
        body.vertices
            .iter_mut()
            .find(|candidate| candidate.id == edge)
            .expect("a vertex")
            .point = moved;
    }
}

/// Split one straight edge a fraction along it, leaving a micro edge at its start.
fn split_edge(body: &mut Body, index: usize, fraction: f64) {
    let edge = body.edges[index].clone();
    let CurveDef::Line {
        origin,
        direction,
        length,
    } = *body.curve(edge.curve).expect("a curve")
    else {
        panic!("the test splits a line");
    };
    let middle_point = origin + direction * (length * fraction);
    let mut next = next_id(body);
    let middle = EntityId::new(next);
    next += 1;
    body.vertices.push(Vertex {
        id: middle,
        point: middle_point,
        tolerance: body.tolerance,
    });
    body.curves.push(CurveDef::line(origin, middle_point));
    let first_curve = body.curves.len() - 1;
    body.curves
        .push(CurveDef::line(middle_point, origin + direction * length));
    let second_curve = body.curves.len() - 1;
    let first = EntityId::new(next);
    next += 1;
    let second = EntityId::new(next);
    body.edges.push(Edge {
        id: first,
        curve: CurveRef(first_curve),
        vertices: [edge.vertices[0], middle],
        tolerance: edge.tolerance,
    });
    body.edges.push(Edge {
        id: second,
        curve: CurveRef(second_curve),
        vertices: [middle, edge.vertices[1]],
        tolerance: edge.tolerance,
    });
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                let mut rewritten = Vec::new();
                for coedge in &loop_.coedges {
                    if coedge.edge != edge.id {
                        rewritten.push(coedge.clone());
                        continue;
                    }
                    match coedge.sense {
                        Sense::Forward => {
                            rewritten.push(Coedge {
                                edge: first,
                                sense: Sense::Forward,
                                pcurve: None,
                            });
                            rewritten.push(Coedge {
                                edge: second,
                                sense: Sense::Forward,
                                pcurve: None,
                            });
                        }
                        Sense::Reversed => {
                            rewritten.push(Coedge {
                                edge: second,
                                sense: Sense::Reversed,
                                pcurve: None,
                            });
                            rewritten.push(Coedge {
                                edge: first,
                                sense: Sense::Reversed,
                                pcurve: None,
                            });
                        }
                    }
                }
                loop_.coedges = rewritten;
            }
        }
    }
    body.edges.retain(|candidate| candidate.id != edge.id);
}

/// Turn a face over: its own side, the order of every loop, and the sense of every coedge.
fn turn_face(face: &mut Face) {
    face.sense = face.sense.flipped();
    for loop_ in &mut face.loops {
        loop_.coedges.reverse();
        for coedge in &mut loop_.coedges {
            coedge.sense = coedge.sense.flipped();
        }
    }
}

/// The first coedge's pcurve, replaced by one that describes a different run.
fn corrupt_one_pcurve(body: &mut Body) {
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if coedge.pcurve.is_some() {
                        coedge.pcurve = Some(PCurve::Line2 {
                            from: Point2::new(1.0e3, 1.0e3),
                            to: Point2::new(1.0e3, 2.0e3),
                        });
                        return;
                    }
                }
            }
        }
    }
    panic!("the body states no pcurve to corrupt");
}

/// Every identity the journal names exists in the healed body, and every merge's survivor is one of
/// the identities it joined. A journal stated in the input's ids would pass `PartialEq` and still be
/// about a body that is not the one returned.
fn assert_journal_names(body: &Body, journal: &TopologyJournal) {
    let faces: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.id)
        .collect();
    let named = |id: EntityId| {
        id == body.id || body.vertex(id).is_some() || body.edge(id).is_some() || faces.contains(&id)
    };
    for change in journal.changes() {
        match change {
            TopologyChange::Created { id } => {
                assert!(named(*id), "the created identity {id:?} is in the body");
            }
            TopologyChange::Merged { from, into } => {
                assert!(named(*into), "the merge survivor {into:?} is in the body");
                assert!(
                    from.contains(into),
                    "the survivor is one of the identities it joined: {from:?} -> {into:?}"
                );
            }
            TopologyChange::Deleted { id } => {
                assert!(
                    !named(*id),
                    "the deleted identity {id:?} is gone from the body"
                );
            }
            TopologyChange::Split { .. } => {}
        }
    }
}

fn normal_of(body: &Body, face: usize) -> Vector3 {
    match body.surface(body.shells[0].faces[face].surface) {
        Some(SurfaceDef::Plane { normal, .. }) => *normal,
        other => panic!("the tested face is a plane, not {other:?}"),
    }
}

#[test]
fn an_unsewn_box_cylinder_and_ball_sew_into_closed_solids() {
    let cases: Vec<(&str, Body, usize)> = vec![
        ("box", box_body(), 12),
        ("cylinder", cylinder_body(), 3),
        ("ball", ball_body(), 4),
    ];
    for (name, body, expected) in cases {
        assert_eq!(validate(&body), Ok(()), "{name}: the input body is valid");
        let loose = unsew(&body);
        assert_eq!(
            validate(&loose),
            Err(ValidationError::EdgeUse),
            "{name}: an unsewn rim is used once"
        );
        let (healed, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
        assert_eq!(
            report.sewn_edges, expected,
            "{name}: every geometric rim is sewn exactly once"
        );
        assert_eq!(validate(&healed), Ok(()), "{name}: the sewn body closes");
        assert_eq!(
            healed.kind,
            BodyKind::Solid,
            "{name}: the kind is preserved"
        );
        assert_journal_names(&healed, &report.journal);
        assert!(
            report
                .journal
                .changes()
                .iter()
                .any(|change| matches!(change, cadio_model::TopologyChange::Merged { .. })),
            "{name}: the journal says which rims were welded"
        );
    }
}

#[test]
fn a_gap_inside_the_sew_tolerance_is_welded_and_reported() {
    let body = box_body();
    let mut loose = unsew(&body);
    let delta = normal_of(&body, 0) * 5.0e-4;
    shift_face(&mut loose, 0, delta);

    let (healed, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
    assert_eq!(report.sewn_edges, 12, "all twelve rims are sewn");
    assert!(
        report.max_tolerance_inflation >= 5.0e-4,
        "the half-thousandth the repair welded is stated, not hidden: {}",
        report.max_tolerance_inflation
    );
    assert_eq!(validate(&healed), Ok(()), "the healed body validates");
}

#[test]
fn a_gap_wider_than_the_sew_tolerance_is_left_unsewn() {
    let body = box_body();
    let mut loose = unsew(&body);
    let delta = normal_of(&body, 0) * 5.0e-2;
    shift_face(&mut loose, 0, delta);

    let (healed, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
    assert_eq!(
        report.sewn_edges, 8,
        "only the rims that agree are sewn; the shifted face's four are not"
    );
    assert_eq!(
        report.max_tolerance_inflation, 0.0,
        "nothing was widened for a gap the options do not allow"
    );
    assert_ne!(
        validate(&healed),
        Ok(()),
        "a five-hundredth gap is not welded, so the body is still open"
    );
    assert_eq!(
        healed.edges.len(),
        16,
        "the four unsewn rims keep a copy on each side"
    );
    assert!(
        report.notes.iter().any(|note| note.contains("unsewn")),
        "the report names the rims it left alone: {:?}",
        report.notes
    );
}

#[test]
fn a_corrupt_pcurve_is_restated_from_its_edge() {
    let mut body = box_body();
    corrupt_one_pcurve(&mut body);
    assert_eq!(
        validate(&body),
        Err(ValidationError::Sync3d2d),
        "the corrupt rim says two different things"
    );

    let (healed, report) = heal_body(&body, HealOptions::default()).expect("healing options");
    assert!(report.resynced_pcurves > 0, "the rim's pcurve is restated");
    assert_eq!(
        validate(&healed),
        Ok(()),
        "the healed body agrees with itself"
    );
    assert_eq!(report.sewn_edges, 0, "no rim was unsewn");
}

#[test]
fn a_single_flipped_face_is_turned_back() {
    let mut body = box_body();
    turn_face(&mut body.shells[0].faces[1]);
    assert_eq!(
        validate(&body),
        Err(ValidationError::EdgeUse),
        "a face turned over walks its rims the same way as its neighbours"
    );

    let (healed, report) = heal_body(&body, HealOptions::default()).expect("healing options");
    assert!(report.flipped_faces > 0, "a face was turned");
    assert_eq!(validate(&healed), Ok(()), "the healed body closes");
}

#[test]
fn an_inverted_shell_is_turned_inside_out() {
    let mut body = box_body();
    for face in &mut body.shells[0].faces {
        turn_face(face);
    }
    assert_eq!(
        validate(&body),
        Err(ValidationError::PositiveVolume),
        "an inside-out box encloses a negative volume"
    );

    let (healed, report) = heal_body(&body, HealOptions::default()).expect("healing options");
    assert!(report.flipped_faces > 0, "the shell was turned over");
    assert_eq!(
        validate(&healed),
        Ok(()),
        "the healed body encloses material"
    );
}

#[test]
fn a_micro_edge_collapses_cleanly() {
    let mut body = box_body();
    split_edge(&mut body, 0, 1.0e-6);
    let options = HealOptions {
        min_edge_length: 1.0e-3,
        ..HealOptions::default()
    };

    let (healed, report) = heal_body(&body, options).expect("healing options");
    assert_eq!(report.collapsed_micro_edges, 1, "the micro edge is gone");
    assert_eq!(validate(&healed), Ok(()), "the collapsed body is valid");
    assert_eq!(
        healed.vertices.len(),
        8,
        "the split corner is unified back into the box's eight"
    );
    assert_eq!(healed.edges.len(), 12, "the split edge is one edge again");
}

#[test]
fn healing_twice_gives_the_same_body_and_the_same_report() {
    let body = box_body();
    let mut loose = unsew(&body);
    let delta = normal_of(&body, 0) * 5.0e-4;
    shift_face(&mut loose, 0, delta);

    let (first, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
    let (second, again) = heal_body(&loose, HealOptions::default()).expect("healing options");
    assert_eq!(first, second, "K0: the same input heals to the same body");
    assert_eq!(
        report, again,
        "K0: and does the same work, in the same order"
    );
}

#[test]
fn a_tolerance_that_states_no_bound_is_refused() {
    let body = box_body();
    let nonsense = [
        HealOptions {
            sew_tolerance: -1.0,
            ..HealOptions::default()
        },
        HealOptions {
            sew_tolerance: f64::NAN,
            ..HealOptions::default()
        },
        HealOptions {
            min_edge_length: f64::INFINITY,
            ..HealOptions::default()
        },
    ];
    for options in nonsense {
        assert!(
            heal_body(&body, options).is_err(),
            "an option that states no distance is refused: {options:?}"
        );
    }
}

/// Reverse one face's first edge — its curve runs the other way and its corners swap — and turn the
/// coedge with it, so the loop still walks the same run. This is the shape an importer writes when the
/// two sides of a seam were traced from opposite ends.
fn reverse_first_edge(body: &mut Body, index: usize) {
    let edge_id = body.shells[0].faces[index].loops[0].coedges[0].edge;
    let edge = body.edge(edge_id).expect("an edge").clone();
    let CurveDef::Line {
        origin,
        direction,
        length,
    } = *body.curve(edge.curve).expect("a curve")
    else {
        panic!("the test reverses a straight edge");
    };
    body.curves.push(CurveDef::Line {
        origin: origin + direction * length,
        direction: direction * -1.0,
        length,
    });
    let at = body.curves.len() - 1;
    let target = body
        .edges
        .iter_mut()
        .find(|candidate| candidate.id == edge_id)
        .expect("an edge");
    target.curve = CurveRef(at);
    target.vertices.swap(0, 1);
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if coedge.edge == edge_id {
                        coedge.sense = coedge.sense.flipped();
                        // A rim read from the other end states the run it was read from, not the
                        // pcurve the first trace left behind.
                        coedge.pcurve = None;
                    }
                }
            }
        }
    }
}

#[test]
fn a_reversed_free_rim_is_sewn_by_reading_it_backwards() {
    let body = box_body();
    let mut loose = unsew(&body);
    reverse_first_edge(&mut loose, 1);
    assert_eq!(
        validate(&loose),
        Err(ValidationError::EdgeUse),
        "the rims are still free"
    );

    let (healed, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
    assert_eq!(report.sewn_edges, 12, "the reversed rim is welded too");
    assert_eq!(validate(&healed), Ok(()), "the seam closes both ways");
}

#[test]
fn an_unsewn_body_with_a_flipped_face_sews_and_orientates() {
    let body = box_body();
    let mut loose = unsew(&body);
    turn_face(&mut loose.shells[0].faces[1]);
    assert_eq!(validate(&loose), Err(ValidationError::EdgeUse));

    let (healed, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
    assert_eq!(
        report.sewn_edges, 12,
        "the rims are sewn even when they agree in sense"
    );
    assert!(
        report.flipped_faces > 0,
        "the turned face is found once the seam exists"
    );
    assert_eq!(
        validate(&healed),
        Ok(()),
        "the sewn and oriented body closes"
    );
}

#[test]
fn a_flipped_root_face_is_the_only_face_the_report_counts() {
    let mut body = box_body();
    turn_face(&mut body.shells[0].faces[0]);
    assert_eq!(validate(&body), Err(ValidationError::EdgeUse));

    let (healed, report) = heal_body(&body, HealOptions::default()).expect("healing options");
    assert_eq!(
        report.flipped_faces, 1,
        "the report counts the face whose orientation changed, not the flips it took"
    );
    assert_eq!(validate(&healed), Ok(()), "the healed body closes");
}

#[test]
fn an_inverted_unsewn_body_with_a_small_gap_is_sewn_and_turned() {
    let body = box_body();
    let mut loose = unsew(&body);
    let delta = normal_of(&body, 0) * 5.0e-4;
    shift_face(&mut loose, 0, delta);
    for face in &mut loose.shells[0].faces {
        turn_face(face);
    }

    let (healed, report) = heal_body(&loose, HealOptions::default()).expect("healing options");
    assert_eq!(report.sewn_edges, 12, "the half-thousandth gap is welded");
    assert!(
        report.flipped_faces > 0,
        "the inside-out shell is turned after the seam exists"
    );
    assert_eq!(
        validate(&healed),
        Ok(()),
        "the healed body encloses material"
    );
}
