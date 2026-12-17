//! A free-form face with a hole, meshed through its own parameter domain.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// A bilinear patch: the flat square from `origin`, `side` on a side, at height `z`.
fn flat_patch(origin: Point3, side: f64) -> NurbsSurface {
    let (x, y) = (origin.x, origin.y);
    NurbsSurface::new(
        1,
        1,
        vec![
            vec![
                Point3::new(x, y, origin.z),
                Point3::new(x, y + side, origin.z),
            ],
            vec![
                Point3::new(x + side, y, origin.z),
                Point3::new(x + side, y + side, origin.z),
            ],
        ],
        vec![vec![1.0; 2]; 2],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("a patch")
}

/// A slab 40 × 40 × 4 whose two caps are free-form patches, each with a 10 × 10 hole: two loops per
/// cap, four outer walls and four inner walls.
fn slab_with_a_hole() -> Body {
    let side = 40.0;
    let thickness = 4.0;
    let (hole_low, hole_high) = (15.0, 25.0);
    let corner = |x: f64, y: f64, z: f64| Point3::new(x, y, z);

    let mut vertices = Vec::new();
    let mut index = 0u64;
    let mut at = |point: Point3, vertices: &mut Vec<Vertex>| {
        index += 1;
        vertices.push(Vertex {
            id: id(index),
            point,
            tolerance: cadio_model::Tolerance::default(),
        });
        id(index)
    };
    // 4 outer corners at z = 0, then at z = thickness; then the hole's four corners likewise.
    let outer_bottom: Vec<EntityId> = vec![(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)]
        .into_iter()
        .map(|(x, y)| at(corner(x, y, 0.0), &mut vertices))
        .collect();
    let outer_top: Vec<EntityId> = vec![(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)]
        .into_iter()
        .map(|(x, y)| at(corner(x, y, thickness), &mut vertices))
        .collect();
    let hole_bottom: Vec<EntityId> = vec![
        (hole_low, hole_low),
        (hole_high, hole_low),
        (hole_high, hole_high),
        (hole_low, hole_high),
    ]
    .into_iter()
    .map(|(x, y)| at(corner(x, y, 0.0), &mut vertices))
    .collect();
    let hole_top: Vec<EntityId> = vec![
        (hole_low, hole_low),
        (hole_high, hole_low),
        (hole_high, hole_high),
        (hole_low, hole_high),
    ]
    .into_iter()
    .map(|(x, y)| at(corner(x, y, thickness), &mut vertices))
    .collect();

    // Edges: 4 per ring, then the verticals that join the rings corner by corner.
    let point_of = |vertices: &Vec<Vertex>, id: EntityId| {
        vertices
            .iter()
            .find(|v| v.id == id)
            .expect("a vertex")
            .point
    };
    let mut edges = Vec::new();
    let mut curves = Vec::new();
    let edge = |from: EntityId,
                to: EntityId,
                vertices: &Vec<Vertex>,
                edges: &mut Vec<Edge>,
                curves: &mut Vec<CurveDef>| {
        let (a, b) = (point_of(vertices, from), point_of(vertices, to));
        let delta = Vector3::from(b) - Vector3::from(a);
        let length = delta.length();
        curves.push(CurveDef::Line {
            origin: a,
            direction: delta.normalized().expect("a direction"),
            length,
        });
        let id_value = 100 + edges.len() as u64;
        edges.push(Edge {
            id: id(id_value),
            curve: CurveRef(edges.len()),
            vertices: [from, to],
            tolerance: cadio_model::Tolerance::default(),
        });
        id(id_value)
    };
    let ring_edges = |ring: &Vec<EntityId>,
                      vertices: &Vec<Vertex>,
                      edges: &mut Vec<Edge>,
                      curves: &mut Vec<CurveDef>| {
        let mut made = Vec::new();
        for step in 0..4 {
            made.push(edge(
                ring[step],
                ring[(step + 1) % 4],
                vertices,
                edges,
                curves,
            ));
        }
        made
    };
    let outer_bottom_edges = ring_edges(&outer_bottom, &vertices, &mut edges, &mut curves);
    let outer_top_edges = ring_edges(&outer_top, &vertices, &mut edges, &mut curves);
    let hole_bottom_edges = ring_edges(&hole_bottom, &vertices, &mut edges, &mut curves);
    let hole_top_edges = ring_edges(&hole_top, &vertices, &mut edges, &mut curves);
    let mut outer_verticals = Vec::new();
    let mut hole_verticals = Vec::new();
    for step in 0..4 {
        outer_verticals.push(edge(
            outer_bottom[step],
            outer_top[step],
            &vertices,
            &mut edges,
            &mut curves,
        ));
        hole_verticals.push(edge(
            hole_bottom[step],
            hole_top[step],
            &vertices,
            &mut edges,
            &mut curves,
        ));
    }

    let directed_loop = |edges: &[(EntityId, Sense)]| Loop {
        internal: false,
        split: None,
        coedges: edges
            .iter()
            .map(|(edge, sense)| Coedge {
                pcurve: None,
                edge: *edge,
                sense: *sense,
            })
            .collect(),
    };
    let loop_of = |edges: &[EntityId], sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: edges
            .iter()
            .map(|edge| Coedge {
                pcurve: None,
                edge: *edge,
                sense,
            })
            .collect(),
    };
    let mut faces = vec![
        Face {
            domain: None,
            id: id(1),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![
                loop_of(&outer_bottom_edges, Sense::Forward),
                loop_of(&hole_bottom_edges, Sense::Forward),
            ],
            tolerance: cadio_model::Tolerance::default(),
        },
        Face {
            domain: None,
            id: id(2),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![
                loop_of(&outer_top_edges, Sense::Forward),
                loop_of(&hole_top_edges, Sense::Forward),
            ],
            tolerance: cadio_model::Tolerance::default(),
        },
    ];
    // Walls: a quad per side of each ring, as plane faces with straight edges.
    for step in 0..4 {
        let next = (step + 1) % 4;
        // A wall runs bottom[step] → bottom[next] → top[next] → top[step] and back: the top edge
        // and the closing vertical are walked against their own direction.
        let quad = [
            (outer_bottom_edges[step], Sense::Forward),
            (outer_verticals[next], Sense::Forward),
            (outer_top_edges[step], Sense::Reversed),
            (outer_verticals[step], Sense::Reversed),
        ];
        faces.push(Face {
            domain: None,
            id: id(10 + step as u64),
            surface: SurfaceRef(2 + step),
            sense: Sense::Forward,
            loops: vec![directed_loop(&quad)],
            tolerance: cadio_model::Tolerance::default(),
        });
        let quad = [
            (hole_bottom_edges[step], Sense::Forward),
            (hole_verticals[next], Sense::Forward),
            (hole_top_edges[step], Sense::Reversed),
            (hole_verticals[step], Sense::Reversed),
        ];
        faces.push(Face {
            domain: None,
            id: id(20 + step as u64),
            surface: SurfaceRef(6 + step),
            sense: Sense::Forward,
            loops: vec![directed_loop(&quad)],
            tolerance: cadio_model::Tolerance::default(),
        });
    }
    // A wall's outward normal turns the ring's direction by a right angle: outwards for the outer
    // ring, and inwards — into the hole, which is the material's outside — for the hole's ring.
    let wall_surfaces = |ring: &[EntityId], vertices: &Vec<Vertex>, into_the_hole: bool| {
        (0..4)
            .map(|step| {
                let a = point_of(vertices, ring[step]);
                let b = point_of(vertices, ring[(step + 1) % 4]);
                let along = Vector3::from(b) - Vector3::from(a);
                let sign = if into_the_hole { -1.0 } else { 1.0 };
                let outward = Vector3::new(sign * along.y, -sign * along.x, 0.0)
                    .normalized()
                    .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                SurfaceDef::plane(a, outward)
            })
            .collect::<Vec<_>>()
    };
    let mut surfaces: Vec<SurfaceDef> = vec![
        SurfaceDef::nurbs(flat_patch(Point3::new(0.0, 0.0, 0.0), side)),
        SurfaceDef::nurbs(flat_patch(Point3::new(0.0, 0.0, thickness), side)),
    ];
    surfaces.extend(wall_surfaces(&outer_bottom, &vertices, false));
    surfaces.extend(wall_surfaces(&hole_bottom, &vertices, true));
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(900),
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_capped_slab_with_a_hole_meshes_closed_to_its_closed_form() {
    let body = slab_with_a_hole();
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let closed = (40.0 * 40.0 - 10.0 * 10.0) * 4.0;
    let volume = mesh_volume(&mesh);
    let area: f64 = mesh
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            ab.cross(ac).length() / 2.0
        })
        .sum();
    let closed_area = 2.0 * (1600.0 - 100.0) + (160.0 + 40.0) * 4.0;
    eprintln!(
        "{} triangles, closed {}, volume {volume} (closed {closed}), area {area} (closed {closed_area})",
        mesh.len(),
        is_closed(&mesh)
    );
    assert!(is_closed(&mesh), "the slab closes");
    assert!(
        (volume - closed).abs() <= closed * 0.01,
        "the mesh volume is the closed form: {volume} against {closed}"
    );
    assert!(
        (area - closed_area).abs() <= closed_area * 0.01,
        "the mesh area is the closed form: {area} against {closed_area}"
    );
}

/// The cap's boundary is walked with the trim's own samples, one chord each way: that is what lets
/// the walls, which draw the same chords, meet it.
#[test]
fn the_trimmed_cap_walks_its_loops_own_chords() {
    use cadio_kernel::tessellate::tessellate_faces;
    use std::collections::BTreeMap;

    let body = slab_with_a_hole();
    let faces = tessellate_faces(&body, Tolerance::default()).expect("faces");
    let cap = faces
        .iter()
        .find(|(face_id, _)| *face_id == id(2))
        .map(|(_, triangles)| triangles)
        .expect("the top cap");
    let key = |point: Point3| {
        (
            (point.x * 1e9).round() as i64,
            (point.y * 1e9).round() as i64,
            (point.z * 1e9).round() as i64,
        )
    };
    let mut directed: BTreeMap<(_, _), usize> = BTreeMap::new();
    for triangle in cap {
        for (from, to) in [
            (triangle.a, triangle.b),
            (triangle.b, triangle.c),
            (triangle.c, triangle.a),
        ] {
            *directed.entry((key(from), key(to))).or_default() += 1;
        }
    }
    let mut boundary = 0;
    for ((from, to), count) in &directed {
        let back = directed.get(&(*to, *from)).copied().unwrap_or(0);
        assert!(
            (*count == 1 && back == 1) || (*count == 1 && back == 0),
            "edge {from:?} -> {to:?} is walked {count} times and {back} back"
        );
        if back == 0 {
            boundary += 1;
        }
    }
    // Two loops of four straight edges each: eight boundary chords, one way only.
    assert_eq!(boundary, 8, "the cap's two loops are walked once each");
}
