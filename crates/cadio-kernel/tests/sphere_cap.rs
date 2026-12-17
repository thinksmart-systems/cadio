//! A spherical face trimmed by a plane: the cap is meshed from its pole to the trim loop's own
//! samples, so the ring the neighbouring face draws is the ring the cap ends on.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// The ring a cap is trimmed by, drawn as four quarter arcs the way a prism's cap ring is drawn.
/// A face whose ring is one closed circle is *meshed* rather than refused: see
/// `a_face_trimmed_by_a_great_circle_is_a_hemisphere`.
fn ring(radius: f64, height: f64) -> (Vec<CurveDef>, Vec<Edge>, Vec<Vertex>) {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<_> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges = (0..4usize)
        .map(|step| Edge {
            id: id(20 + step as u64),
            curve: CurveRef(step),
            vertices: [id(10 + step as u64), id(10 + ((step + 1) % 4) as u64)],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices = (0..4usize)
        .map(|step| Vertex {
            id: id(10 + step as u64),
            point: curves[step].point_at(0.),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    (curves, edges, vertices)
}

/// The solid a sphere of `radius` is when a plane at `height` cuts its top off: the spherical cap
/// and the disc that closes it walk the same ring in opposite directions.
fn cap_solid(radius: f64, height: f64) -> Body {
    let ring_radius = (radius * radius - height * height).sqrt();
    let (curves, edges, vertices) = ring(ring_radius, height);
    let trim = |sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20
                    + if sense == Sense::Forward {
                        step
                    } else {
                        3 - step
                    }),
                sense,
            })
            .collect(),
    };
    let body = Body {
        kind: cadio_model::BodyKind::Solid,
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
                    loops: vec![trim(Sense::Forward)],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: id(4),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![trim(Sense::Reversed)],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![
            SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius),
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, height),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
        ],
        curves,
        tolerance: Tolerance::default(),
    };
    cadio_kernel::validate::validate(&body).expect("closed spherical cap");
    body
}

/// A cap two thirds of a sphere deep is `pi h^2 (3r - h) / 3` of volume and `2 pi r h` of curved
/// area over `pi a^2` of flat, and its mesh closes because the cap ends on the disc's own ring.
#[test]
fn a_spherical_cap_meshes_closed_to_its_closed_forms() {
    let (radius, height) = (2.0, 1.0);
    let body = cap_solid(radius, height);
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the cap solid closes");
    let closed = std::f64::consts::PI * height * height * (3.0 * radius - height) / 3.0;
    let volume = mesh_volume(&mesh);
    assert!(
        (volume - closed).abs() <= closed * 0.01,
        "the mesh is the closed form's volume: {volume} against {closed}"
    );
    let flat = std::f64::consts::PI * (radius * radius - height * height);
    let curved = 2.0 * std::f64::consts::PI * radius * height;
    let area: f64 = mesh
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            ab.cross(ac).length() / 2.0
        })
        .sum();
    let area_error = (area - (flat + curved)).abs() / (flat + curved);
    assert!(
        area_error <= 1e-3,
        "the mesh is the closed form's area to a part in a thousand: {area} against {}, \
         off by {area_error:e}",
        flat + curved
    );
}

/// A trim ring through the sphere's centre is a hemisphere, and the half is no longer guessed at:
/// the ring's own winding about the face's sense says which half it bounds, so a cap cut in half
/// meshes and closes with its disc.
#[test]
fn a_face_trimmed_by_a_great_circle_is_a_hemisphere() {
    let radius: f64 = 2.0;
    let body = cap_solid(radius, 0.0);
    let mesh = tessellate(&body, Tolerance::default()).expect("a hemisphere and its disc");
    assert!(is_closed(&mesh), "the hemisphere closes with its disc");
    let volume = mesh_volume(&mesh);
    let closed = 2.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
    assert!(
        (volume - closed).abs() <= closed * 1e-2,
        "the hemisphere reads {volume} against {closed}"
    );
}

/// The gap to the closed form is a mesh-resolution gap, and the rate is measured for the volume
/// and the area alike: finer meshes close both as the inverse of the triangle count, which is
/// second order in the spacing.
#[test]
fn a_finer_mesh_closes_the_gap_at_the_declared_rate() {
    let (radius, height) = (2.0, 1.0);
    let closed_volume = std::f64::consts::PI * height * height * (3.0 * radius - height) / 3.0;
    let flat = std::f64::consts::PI * (radius * radius - height * height);
    let closed_area = 2.0 * std::f64::consts::PI * radius * height + flat;
    let measured = |linear: f64| {
        let mut body = cap_solid(radius, height);
        body.tolerance = Tolerance::default()
            .with_linear(linear)
            .expect("valid linear tolerance");
        let mesh = tessellate(&body, body.tolerance).expect("a mesh");
        assert!(is_closed(&mesh), "the {linear:e} mesh closes");
        let area: f64 = mesh
            .iter()
            .map(|triangle| {
                let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
                let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
                ab.cross(ac).length() / 2.0
            })
            .sum();
        (
            (mesh_volume(&mesh) - closed_volume).abs() / closed_volume,
            (area - closed_area).abs() / closed_area,
            mesh.len() as f64,
        )
    };
    let coarse = measured(2e-2);
    let middle = measured(2e-3);
    let fine = measured(2e-5);
    let order = |first: f64, second: f64, triangles: (f64, f64)| {
        (first / second).ln() / (triangles.1 / triangles.0).ln()
    };
    let volume_rate = [
        order(coarse.0, middle.0, (coarse.2, middle.2)),
        order(middle.0, fine.0, (middle.2, fine.2)),
    ];
    let area_rate = [
        order(coarse.1, middle.1, (coarse.2, middle.2)),
        order(middle.1, fine.1, (middle.2, fine.2)),
    ];
    assert!(
        volume_rate.iter().all(|rate| *rate >= 0.7),
        "the volume closes as the inverse of the triangle count or faster: {volume_rate:?} from \
         errors {:e}, {:e}, {:e}",
        coarse.0,
        middle.0,
        fine.0
    );
    assert!(
        area_rate.iter().all(|rate| *rate >= 0.7),
        "and the area does too: {area_rate:?} from errors {:e}, {:e}, {:e}",
        coarse.1,
        middle.1,
        fine.1
    );
    assert!(
        fine.0 < 1e-3 && fine.1 < 1e-3,
        "and the closure's own sampling is inside a part in a thousand for both: {:e} volume, \
         {:e} area",
        fine.0,
        fine.1
    );
}

/// The cap's own triangles are a patch and not a pile: no edge is walked twice the same way, and
/// the trim ring is walked exactly once, which is what lets the disc that closes it pair with it.
#[test]
fn a_cap_is_a_patch_with_one_boundary_and_no_duplicated_edge() {
    use cadio_kernel::tessellate::tessellate_faces;
    use std::collections::BTreeMap;

    let (radius, height) = (2.0, 1.0);
    let whole = cap_solid(radius, height);
    let cap_only = Body {
        kind: cadio_model::BodyKind::Solid,
        shells: vec![Shell {
            boundary: None,
            faces: vec![whole.shells[0].faces[0].clone()],
        }],
        ..whole
    };
    let faces = tessellate_faces(&cap_only, Tolerance::default()).expect("a cap");
    let triangles = &faces[0].1;
    type Corner = (i64, i64, i64);
    let key = |point: Point3| -> Corner {
        (
            (point.x * 1e9).round() as i64,
            (point.y * 1e9).round() as i64,
            (point.z * 1e9).round() as i64,
        )
    };
    let mut directed: BTreeMap<_, usize> = BTreeMap::new();
    for triangle in triangles {
        for (from, to) in [
            (triangle.a, triangle.b),
            (triangle.b, triangle.c),
            (triangle.c, triangle.a),
        ] {
            *directed.entry((key(from), key(to))).or_default() += 1;
        }
    }
    let mut walked_once = 0;
    let mut walked_twice = 0;
    for ((from, to), count) in &directed {
        let back = directed.get(&(*to, *from)).copied().unwrap_or(0);
        match (count, back) {
            (1, 1) => walked_twice += 1,
            (1, 0) => walked_once += 1,
            _ => panic!("edge {from:?} -> {to:?} is walked {count} times and {back} back"),
        }
    }
    // Every interior edge is walked both ways, and the trim ring is walked one way only: the
    // boundary edges close one cycle, each vertex entered once and left once.
    assert!(walked_twice > 0, "a patch has an interior");
    let boundary: Vec<(Corner, Corner)> = directed
        .iter()
        .filter(|(edge, count)| **count == 1 && !directed.contains_key(&(edge.1, edge.0)))
        .map(|(edge, _)| *edge)
        .collect();
    assert_eq!(
        boundary.len(),
        walked_once,
        "the boundary is counted the way it is walked"
    );
    let mut out: BTreeMap<Corner, usize> = BTreeMap::new();
    let mut into: BTreeMap<Corner, usize> = BTreeMap::new();
    for (from, to) in &boundary {
        *out.entry(*from).or_default() += 1;
        *into.entry(*to).or_default() += 1;
    }
    assert!(
        out.values().all(|count| *count == 1) && into.values().all(|count| *count == 1),
        "each boundary vertex is left once and entered once, so the trim is one cycle"
    );
    assert!(
        boundary.len() > 100,
        "the trim ring is sampled finely: {} chords",
        boundary.len()
    );
    assert!(
        triangles.len() > 100,
        "the patch is meshed, not a stub: {} triangles",
        triangles.len()
    );
}

#[test]
fn a_cap_body_weighs_its_closed_form_not_a_geodesic_polygon() {
    // A sphere cap cut at z = 3 of a radius-5 sphere is small-circle bounded, height h = 2:
    // `V = π h² (3R − h) / 3`. Girard's formula measures the *geodesic polygon* through the boundary's corners
    // instead and read 31.39407191818472; the cap's own closed form is 54.454272662223076.
    let cut = cap_solid(5.0, 3.0);
    let wanted = std::f64::consts::PI * 4.0 * (15.0 - 2.0) / 3.0;
    let weighed = mass::volume(&cut);
    println!("cap body weighs {weighed} against the closed form {wanted}");
    assert!(
        (weighed - wanted).abs() <= wanted * 1e-9,
        "a cap is not a geodesic polygon: {weighed} against {wanted}"
    );

    // The **other** cap: a ring at z = −0.5 of a radius-5 sphere cuts a cap of height 5.5, more than half the
    // sphere. The same ring, the same curves, the opposite side — and the closed form of *that* side, not of the
    // small one (which read 222.6 for a body whose volume is 300.94).
    let large = mass::volume(&cap_solid(5.0, -0.5));
    let height = 5.0 - (-0.5);
    let wanted = std::f64::consts::PI * height * height * (15.0 - height) / 3.0;
    println!("large cap weighs {large} against the closed form {wanted}");
    assert!(
        (large - wanted).abs() <= wanted * 1e-9,
        "a cap larger than a hemisphere weighs its own region: {large} against {wanted}"
    );

    // And the same body at the equator is a hemisphere, `2/3 π R³`.
    let hemisphere = mass::volume(&cap_solid(5.0, 0.0));
    let wanted = 2.0 / 3.0 * std::f64::consts::PI * 125.0;
    assert!(
        (hemisphere - wanted).abs() <= wanted * 1e-9,
        "a hemisphere weighs {hemisphere} against {wanted}"
    );
}

#[test]
fn a_reversed_spherical_cap_negates_both_mass_and_mesh_volume() {
    let (radius, height) = (5.0, 2.0);
    let mut reversed = cap_solid(radius, height);
    for face in &mut reversed.shells[0].faces {
        face.sense = Sense::Reversed;
        for loop_ in &mut face.loops {
            loop_.coedges.reverse();
            for coedge in &mut loop_.coedges {
                coedge.sense = match coedge.sense {
                    Sense::Forward => Sense::Reversed,
                    Sense::Reversed => Sense::Forward,
                };
            }
        }
    }
    let cap_h = radius - height;
    let expected = -(std::f64::consts::PI * cap_h * cap_h * (3.0 * radius - cap_h) / 3.0);
    let exact_vol = mass::volume(&reversed);
    assert!(
        (exact_vol - expected).abs() <= expected.abs() * 1e-9,
        "reversed cap mass::volume {exact_vol} vs {expected}"
    );
    let mesh = tessellate(&reversed, Tolerance::default()).expect("reversed cap mesh");
    assert!(is_closed(&mesh), "reversed cap mesh closes");
    let meshed_vol = mesh_volume(&mesh);
    assert!(
        meshed_vol < 0.0 && (meshed_vol - expected).abs() <= expected.abs() * 1e-2,
        "reversed cap mesh_volume {meshed_vol} vs {expected}"
    );
}
