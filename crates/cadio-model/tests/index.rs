//! The index answers the same questions as the scans, in one array read instead of a walk.

use cadio_model::{
    Body, BodyIndex, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

/// A body whose entities are a chain: `n` edges over `n + 1` vertices, and one face that bounds every edge.
fn chain(n: u64) -> Body {
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell { faces: Vec::new() }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: vec![CurveDef::Line {
            origin: Point3::new(0.0, 0.0, 0.0),
            direction: Vector3::new(1.0, 0.0, 0.0),
            length: 1.0,
        }],
        tolerance: Tolerance::default(),
    };
    for index in 0..=n {
        body.vertices.push(Vertex {
            id: EntityId::new(100 + index),
            point: Point3::new(index as f64, 0.0, 0.0),
            tolerance: Tolerance::default(),
        });
    }
    for index in 0..n {
        body.edges.push(Edge {
            id: EntityId::new(1_000 + index),
            curve: CurveRef(0),
            vertices: [EntityId::new(100 + index), EntityId::new(101 + index)],
            tolerance: Tolerance::default(),
        });
    }
    body.shells[0].faces.push(Face {
        id: EntityId::new(9_000),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: body
                .edges
                .iter()
                .map(|edge| Coedge {
                    pcurve: None,
                    edge: edge.id,
                    sense: Sense::Forward,
                })
                .collect(),
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: Tolerance::default(),
    });
    body
}

#[test]
fn the_index_answers_what_the_scans_answer() {
    let body = chain(6);
    let index = BodyIndex::new(&body);
    for vertex in &body.vertices {
        assert_eq!(
            index.vertex(&body, vertex.id).map(|found| found.id),
            body.vertex(vertex.id).map(|found| found.id),
            "vertex {:?}",
            vertex.id
        );
    }
    for edge in &body.edges {
        assert_eq!(
            index.edge(&body, edge.id).map(|found| found.id),
            body.edge(edge.id).map(|found| found.id)
        );
        assert_eq!(
            index.faces_of_edge(edge.id),
            body.faces_of_edge(edge.id).as_slice(),
            "edge {:?} bounds the same faces",
            edge.id
        );
        assert_eq!(index.faces_of_edge(edge.id).len(), 1);
    }
    for vertex in &body.vertices {
        assert_eq!(
            index.edges_of_vertex(vertex.id),
            body.edges_of_vertex(vertex.id).as_slice(),
            "vertex {:?} ends the same edges",
            vertex.id
        );
    }
    // An id the body does not have bounds nothing, and an id past the table is not a panic.
    assert!(index.faces_of_edge(EntityId::new(77_777)).is_empty());
    assert!(index.edges_of_vertex(EntityId::new(77_777)).is_empty());
    assert!(index.edge(&body, EntityId::new(77_777)).is_none());
    assert!(index.vertex(&body, EntityId::new(77_777)).is_none());
}

#[test]
fn an_index_read_does_not_grow_with_the_body_and_a_scan_does() {
    // The point of the index is the shape of the curve, not the constant. At 8x the entities an index read stays
    // where it was; `Body::faces_of_edge` walks every face and every loop, so it multiplies. Times are printed
    // because a clock is not a judge — the ratio is the assertion, and it is generous enough to survive a shared
    // machine (an `O(1)` answer is 1x; the scan is 8x).
    fn time<T>(rounds: usize, mut each: impl FnMut() -> T) -> (f64, T) {
        let start = std::time::Instant::now();
        let mut last = each();
        for _ in 1..rounds {
            last = each();
        }
        (start.elapsed().as_secs_f64() / rounds as f64, last)
    }

    let per_read = |body: &Body| {
        let index = BodyIndex::new(body);
        let ids: Vec<EntityId> = body.edges.iter().map(|edge| edge.id).collect();
        let rounds = 200;
        let (index_time, _) = time(rounds, || {
            let mut total = 0usize;
            for id in &ids {
                total += index.faces_of_edge(*id).len();
            }
            total
        });
        let (scan_time, _) = time(rounds, || {
            let mut total = 0usize;
            for id in &ids {
                total += body.faces_of_edge(*id).len();
            }
            total
        });
        (index_time, scan_time)
    };

    let small = chain(500);
    let large = chain(4_000);
    let (small_index, small_scan) = per_read(&small);
    let (large_index, large_scan) = per_read(&large);
    eprintln!(
        "adjacency: index {:.1} ns/answer at 500 edges, {:.1} at 4000; scan {:.1} ns/answer at 500, {:.1} at 4000",
        small_index / 500.0 * 1e9,
        large_index / 4_000.0 * 1e9,
        small_scan / 500.0 * 1e9,
        large_scan / 4_000.0 * 1e9
    );
    let (small_each, large_each) = (small_index / 500.0, large_index / 4_000.0);
    assert!(
        large_each < small_each * 3.0,
        "an index read is one array access whatever the body's size: {small_each:e} per answer at 500, \
         {large_each:e} at 4000"
    );
}

#[test]
fn a_closed_edge_ends_at_its_vertex_once() {
    // A closed circular edge states its single vertex twice (`vertices == [v, v]`). "Which edges end here" names
    // each edge once, and the index has to agree with the body's own scan.
    let mut body = chain(1);
    body.edges[0].vertices = [EntityId::new(100), EntityId::new(100)];
    let vertex = EntityId::new(100);
    assert_eq!(body.edges_of_vertex(vertex), vec![body.edges[0].id]);
    let index = BodyIndex::new(&body);
    assert_eq!(
        index.edges_of_vertex(vertex),
        body.edges_of_vertex(vertex).as_slice(),
        "a closed edge is one edge at that vertex, not two"
    );
}

#[test]
fn a_malformed_body_does_not_panic_the_index() {
    // An edge naming a vertex the body does not have, and a coedge naming an edge the body does not have. Both are
    // bodies `validate` refuses; building an index of one must not be the place it explodes.
    let mut body = chain(3);
    body.edges[1].vertices = [EntityId::new(9_000), EntityId::new(100)];
    body.shells[0].faces[0].loops[0].coedges.push(Coedge {
        pcurve: None,
        edge: EntityId::new(9_500),
        sense: Sense::Forward,
    });
    let index = BodyIndex::new(&body);
    // It answers rather than exploding, and it answers what the body's own scans answer — including the ids the body
    // claims but does not hold.
    for id in [9_000u64, 9_500] {
        assert_eq!(
            index.edges_of_vertex(EntityId::new(id)),
            body.edges_of_vertex(EntityId::new(id)).as_slice(),
            "vertex {id}"
        );
        assert_eq!(
            index.faces_of_edge(EntityId::new(id)),
            body.faces_of_edge(EntityId::new(id)).as_slice(),
            "edge {id}"
        );
        assert_eq!(
            index.vertex(&body, EntityId::new(id)).is_some(),
            body.vertex(EntityId::new(id)).is_some(),
            "vertex {id} by position"
        );
    }
    assert_eq!(index.faces_of_edge(body.edges[0].id).len(), 1);
}

#[test]
fn ids_near_the_top_of_the_range_do_not_become_an_allocation() {
    // A body numbered from a counter far away: a dense table over these ids would be petabytes. The index falls back
    // to a sparse one and still answers — and building it is a moment's work rather than a kill.
    let mut body = chain(2);
    let far = u64::MAX - 3;
    body.vertices[0].id = EntityId::new(far);
    body.edges[0].vertices[0] = EntityId::new(far);
    let index = BodyIndex::new(&body);
    assert_eq!(
        index.edges_of_vertex(EntityId::new(far)),
        body.edges_of_vertex(EntityId::new(far)).as_slice()
    );
    assert!(index.vertex(&body, EntityId::new(far)).is_some());
}
