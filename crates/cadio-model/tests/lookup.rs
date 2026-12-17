//! An id lookup answers correctly whether or not the body's list happens to be sorted.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::{Body, CurveDef, CurveRef, Edge, EntityId, Point3, Tolerance, Vector3, Vertex};

fn body_with(edges: Vec<(u64, [u64; 2])>) -> Body {
    let vertices: Vec<Vertex> = (1..=4)
        .map(|index| Vertex {
            id: EntityId::new(index),
            point: Point3::new(index as f64, 0.0, 0.0),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let edges: Vec<Edge> = edges
        .into_iter()
        .map(|(id, [from, to])| Edge {
            id: EntityId::new(id),
            curve: CurveRef(0),
            vertices: [EntityId::new(from), EntityId::new(to)],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(99),
        sweep: None,
        shells: Vec::new(),
        edges,
        vertices,
        surfaces: Vec::new(),
        curves: vec![CurveDef::Line {
            origin: Point3::new(0.0, 0.0, 0.0),
            direction: Vector3::new(1.0, 0.0, 0.0),
            length: 1.0,
        }],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_sorted_body_answers_in_log_n_and_an_unsorted_one_still_answers() {
    // The kernel appends ids in creation order, which is what makes a binary search legal. The hit is verified
    // before it is believed, so a body whose edges were written in another order is answered by the scan rather
    // than by the wrong neighbour.
    let sorted = body_with(vec![(1, [1, 2]), (2, [2, 3]), (3, [3, 4])]);
    for id in 1..=3 {
        assert!(
            sorted.edge(EntityId::new(id)).is_some(),
            "a sorted body finds edge {id}"
        );
    }
    let shuffled = body_with(vec![(3, [3, 4]), (1, [1, 2]), (2, [2, 3])]);
    for (id, from) in [(1u64, 1u64), (2, 2), (3, 3)] {
        let edge = shuffled.edge(EntityId::new(id)).expect("the edge");
        assert_eq!(
            edge.id,
            EntityId::new(id),
            "the right edge, not a neighbour"
        );
        assert_eq!(
            edge.vertices[0],
            EntityId::new(from),
            "with its own vertices"
        );
    }
    assert!(
        shuffled.edge(EntityId::new(7)).is_none(),
        "and an id the body does not hold is not found"
    );
}

#[test]
fn the_body_answers_which_faces_use_an_edge_and_which_edges_touch_a_vertex() {
    // A shell of three faces over three edges: face 10 uses edges 1 and 2, face 11 uses 2 and 3, face 12 uses 3 and
    // 1. Every edge is used by exactly two faces, and every vertex by the edges that end at it.
    use cadio_model::{Coedge, Face, Loop, Sense, Shell, SurfaceRef};
    let loop_of = |edges: [u64; 2]| Loop {
        coedges: edges
            .iter()
            .map(|edge| Coedge {
                pcurve: None,
                edge: EntityId::new(*edge),
                sense: Sense::Forward,
            })
            .collect(),
        split: None,
        internal: false,
    };
    let face = |id: u64, edges: [u64; 2]| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![loop_of(edges)],
        domain: None,
        tolerance: cadio_model::Tolerance::default(),
    };
    let mut body = body_with(vec![(1, [1, 2]), (2, [2, 3]), (3, [3, 1])]);
    body.shells = vec![Shell {
        boundary: None,
        faces: vec![face(10, [1, 2]), face(11, [2, 3]), face(12, [3, 1])],
    }];

    for edge in 1..=3u64 {
        let faces = body.faces_of_edge(EntityId::new(edge));
        assert_eq!(faces.len(), 2, "edge {edge} bounds two faces: {faces:?}");
        assert_eq!(
            faces,
            body.faces_of_edge(EntityId::new(edge)),
            "the answer is in a stable order"
        );
    }
    assert_eq!(
        body.faces_of_edge(EntityId::new(1)),
        vec![EntityId::new(10), EntityId::new(12)],
        "the body's own face order, not the order they were asked about"
    );

    assert_eq!(
        body.edges_of_vertex(EntityId::new(2)),
        vec![EntityId::new(1), EntityId::new(2)],
        "vertex 2 ends edges 1 and 2, in the body's edge order"
    );
    assert_eq!(
        body.edges_of_vertex(EntityId::new(1)),
        vec![EntityId::new(1), EntityId::new(3)],
        "vertex 1 ends edges 1 and 3"
    );
    assert!(
        body.faces_of_edge(EntityId::new(77)).is_empty()
            && body.edges_of_vertex(EntityId::new(77)).is_empty(),
        "an id the body does not have bounds nothing"
    );
}

#[test]
fn a_binary_search_does_not_grow_like_a_scan() {
    // The timing print in `cadio-kernel/tests/lookup_cost.rs` states a number; this states the *shape*. At 8x the
    // edges, a verified binary search answers within 3x of its small-body time — a scan would multiply by eight.
    fn body(n: u64) -> Body {
        let mut body = body_with(Vec::new());
        body.vertices.clear();
        for index in 0..=n {
            body.vertices.push(Vertex {
                id: EntityId::new(1_000 + index),
                point: Point3::new(index as f64, 0.0, 0.0),
                tolerance: Tolerance::default(),
            });
        }
        for index in 0..n {
            body.edges.push(Edge {
                id: EntityId::new(1 + index),
                curve: CurveRef(0),
                vertices: [EntityId::new(1_000 + index), EntityId::new(1_001 + index)],
                tolerance: Tolerance::default(),
            });
        }
        body
    }
    fn per_lookup(body: &Body, rounds: usize) -> f64 {
        let ids: Vec<EntityId> = body.edges.iter().map(|edge| edge.id).collect();
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            for id in &ids {
                assert!(body.edge(*id).is_some());
            }
        }
        start.elapsed().as_secs_f64() / (rounds * ids.len()) as f64
    }
    let small = body(500);
    let large = body(4_000);
    // Alternate sizes and keep the best of each to reduce scheduler noise.
    let (mut small_each, mut large_each) = (f64::INFINITY, f64::INFINITY);
    for _ in 0..5 {
        small_each = small_each.min(per_lookup(&small, 100));
        large_each = large_each.min(per_lookup(&large, 100));
    }
    eprintln!(
        "Body::edge: {:.1} ns/lookup at 500 edges, {:.1} at 4000",
        small_each * 1e9,
        large_each * 1e9
    );
    assert!(
        large_each < small_each * 3.0,
        "a verified binary search grows by a few comparisons, not by four times the body: {small_each:e} against \
         {large_each:e}"
    );
}
