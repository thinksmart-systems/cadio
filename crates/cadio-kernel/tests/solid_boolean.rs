//! A boolean of two solids, held to the volume arithmetic that needs no reference.

use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::extrude_on;
use cadio_kernel::solid_boolean::{combine_bodies, merge_faces};
use cadio_kernel::{extrude, mass};
use cadio_model::{Plane, Point3, Profile, Tolerance, Vector3};

fn box_at(x: f64) -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(x, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let _ = plane;
    extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

/// The same box moved in x, y and z, so no pair of faces is coplanar: the overlap is
/// 5 × 5 × 7.5 and every intersection is transversal, which is this closure's case.
fn shifted_box() -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(5.0, 5.0, 2.5),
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

#[test]
fn two_overlapping_boxes_give_the_three_volumes() {
    let a = box_at(0.0);
    let b = shifted_box();
    assert!((mass::volume(&a) - 1000.0).abs() <= 1e-9);
    assert!((mass::volume(&b) - 1000.0).abs() <= 1e-9);

    let union =
        combine_bodies(&a, &b, BooleanOperation::Union, Tolerance::default()).expect("a union");
    cadio_kernel::validate::validate(&union).expect("the union is a solid");
    // Cells on one surface that share an edge become one face: the decomposition splits them and
    // the result joins them back, so the count is the count a person reading the body expects.
    assert_eq!(
        union.face_count(),
        24,
        "one face per cell: the cells are not merged"
    );
    let joined = merge_faces(&union, Tolerance::default());
    cadio_kernel::validate::validate(&joined).expect("the joined union is a solid");
    assert!(
        joined.face_count() < union.face_count(),
        "the cells on one surface are joined: {} against {}",
        joined.face_count(),
        union.face_count()
    );
    assert!(
        (mass::volume(&joined) - mass::volume(&union)).abs() <= 1e-9,
        "joining faces does not move a volume"
    );
    assert!(
        (mass::volume(&union) - 1812.5).abs() <= 1e-9,
        "the union is {:.17}",
        mass::volume(&union)
    );

    let difference = combine_bodies(&a, &b, BooleanOperation::Removal, Tolerance::default())
        .expect("a difference");
    cadio_kernel::validate::validate(&difference).expect("the difference is a solid");
    assert_eq!(
        difference.face_count(),
        15,
        "one face per cell: the cells are not merged"
    );
    assert!(
        (mass::volume(&difference) - 812.5).abs() <= 1e-9,
        "the difference is {:.17}",
        mass::volume(&difference)
    );

    let intersection = combine_bodies(&a, &b, BooleanOperation::Intersection, Tolerance::default())
        .expect("an intersection");
    cadio_kernel::validate::validate(&intersection).expect("the intersection is a solid");
    assert_eq!(intersection.face_count(), 6, "the overlap is a box");
    assert!(
        (mass::volume(&intersection) - 187.5).abs() <= 1e-9,
        "the intersection is {:.17}",
        mass::volume(&intersection)
    );
}

/// Two boxes that share a face union into one solid: the shared face is a boundary both bodies
/// state, and facing each other it is a seam inside the result, so it goes.
#[test]
fn boxes_that_share_a_face_union_into_one_solid() {
    let a = box_at(0.0);
    let b = shifted_by_ten();
    let body = combine_bodies(&a, &b, BooleanOperation::Union, Tolerance::default())
        .expect("two boxes side by side are one solid");
    cadio_kernel::validate::validate(&body).expect("a solid");
    assert_eq!(body.shells.len(), 1, "one piece");
    assert!(
        (mass::volume(&body) - 2000.0).abs() <= 1e-9,
        "the two boxes add up: {}",
        mass::volume(&body)
    );
    let joined = merge_faces(&body, Tolerance::default());
    assert_eq!(joined.face_count(), 6, "a 20 x 10 x 10 box: six faces");
}

/// The same coincidence in a cut has no side to keep, and the refusal says which operation and
/// which case: a coincident face is a union's to drop, not a cut's.
#[test]
fn a_cut_whose_tool_meets_the_kept_body_face_to_face_is_refused_by_name() {
    let a = box_at(0.0);
    let b = shifted_only_in_x();
    match combine_bodies(&a, &b, BooleanOperation::Removal, Tolerance::default()) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("coincident"), "{reason}");
            assert!(reason.contains("union's to drop"), "{reason}");
        }
        other => panic!("expected the coincident-face refusal, got {other:?}"),
    }
}

/// Two boxes that meet along an edge share no material, and the refusal names the edge that does
/// not close rather than saying only "not a manifold".
#[test]
fn boxes_that_touch_along_an_edge_are_refused_naming_the_edge() {
    let a = box_at(0.0);
    let plane = Plane::new(
        Point3::new(10.0, 10.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let b = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box at the other corner");
    match combine_bodies(&a, &b, BooleanOperation::Union, Tolerance::default()) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("tangent contact"), "{reason}");
            assert!(reason.contains("edge "), "{reason}");
        }
        other => panic!("expected the tangent refusal, got {other:?}"),
    }
}

/// The same box moved one whole width along x, so the two share exactly the x = 5 face.
fn shifted_by_ten() -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(10.0, 0.0, 0.0),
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
    .expect("a box beside the first")
}

/// The same box moved along x alone, so its y and z faces lie in the other box's planes.
fn shifted_only_in_x() -> cadio_model::Body {
    let plane = Plane::new(
        Point3::new(5.0, 0.0, 0.0),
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

#[test]
fn a_concave_solid_is_combined_with_the_same_arithmetic() {
    // An L-shaped prism and a box that shares none of its planes: the overlap is 8 × 5 plus
    // 5 × 3 of area over 7.5 mm, so the three volumes are 1787.5, 1147.5 and 412.5.
    let outline = cadio_model::Profile::polyline(&[
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(20.0, 0.0),
        cadio_model::Point2::new(20.0, 6.0),
        cadio_model::Point2::new(6.0, 6.0),
        cadio_model::Point2::new(6.0, 12.0),
        cadio_model::Point2::new(0.0, 12.0),
    ])
    .expect("an L");
    let prism = extrude(
        &outline,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("an L prism");
    let tool = {
        let plane = Plane::new(
            Point3::new(5.0, 5.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::rectangle(8.0, 8.0),
            plane,
            Limit::offset(5.0),
            Limit::offset(5.0),
            Tolerance::default(),
        )
        .expect("a box")
    };

    for (operation, expected) in [
        (BooleanOperation::Union, 1787.5),
        (BooleanOperation::Removal, 1147.5),
        (BooleanOperation::Intersection, 412.5),
    ] {
        let combined = combine_bodies(&prism, &tool, operation, Tolerance::default())
            .unwrap_or_else(|error| panic!("{operation:?} was refused: {error:?}"));
        cadio_kernel::validate::validate(&combined).expect("a solid");
        let volume = mass::volume(&combined);
        assert!(
            (volume - expected).abs() <= 1e-9,
            "{operation:?} is {volume} against {expected}"
        );
    }
}

#[test]
fn disjoint_boxes_are_refused_and_an_empty_intersection_says_so() {
    let a = box_at(0.0);
    let far = {
        let plane = Plane::new(
            Point3::new(100.0, 0.0, 0.0),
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
        .expect("a far box")
    };
    // Two pieces that do not touch are two shells rather than a refusal: a union of disjoint
    // solids is still a solid, and a reader can count what it left.
    let both = combine_bodies(&a, &far, BooleanOperation::Union, Tolerance::default())
        .expect("a union of two disjoint solids is two pieces");
    assert_eq!(both.shells.len(), 2, "one shell per piece");
    let volume = cadio_kernel::mass::volume(&both);
    let one = cadio_kernel::mass::volume(&a) + cadio_kernel::mass::volume(&far);
    assert!((volume - one).abs() < 1e-9, "{volume} against {one}");
    match combine_bodies(
        &a,
        &far,
        BooleanOperation::Intersection,
        Tolerance::default(),
    ) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("nothing"), "{reason}");
        }
        other => panic!("expected the empty-intersection refusal, got {other:?}"),
    }
}

/// A removal whose tool crosses the kept body completely leaves two solids, and two solids are two
/// shells: the volume is the whole minus the slab, the mesh closes, and the result validates.
#[test]
fn a_cut_that_crosses_the_body_leaves_two_solids() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
    use cadio_kernel::{Limit, extrude, solid_boolean::combine_bodies};
    use cadio_model::{Profile, Tolerance};

    let boxy = |width: f64, height: f64, below: f64, above: f64| {
        extrude(
            &Profile::rectangle(width, height),
            Limit::offset(below),
            Limit::offset(above),
            Tolerance::default(),
        )
        .expect("a prism")
    };
    // A 40 x 20 x 6 box, and a 10-wide slab across it with room to spare either side.
    let target = boxy(40.0, 20.0, 3.0, 3.0);
    let tool = boxy(10.0, 60.0, 20.0, 20.0);
    let body = combine_bodies(
        &target,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("the cut leaves two pieces");
    assert_eq!(body.shells.len(), 2, "one shell per piece");
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - 3600.0).abs() < 1e-9,
        "40 x 20 x 6 less a 10-wide slab: {volume}"
    );
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "both pieces are closed");
    assert!(
        (mesh_volume(&mesh) - volume).abs() < 1e-6,
        "the mesh is the body"
    );
}

/// A plate with a rectangular hole through it: the caps are rings, and the cells that make them
/// are joined back into one face each, so the count is what a person reading the body sees.
#[test]
fn a_plate_with_a_rectangular_hole_has_one_face_per_surface() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};

    let plate = box_at(0.0);
    let hole = {
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::rectangle(4.0, 4.0),
            plane,
            Limit::offset(20.0),
            Limit::offset(20.0),
            Tolerance::default(),
        )
        .expect("a tool through the plate")
    };
    let body = combine_bodies(
        &plate,
        &hole,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    let body = merge_faces(&body, Tolerance::default());
    cadio_kernel::validate::validate(&body).expect("a solid");
    // The top and bottom rings, the four sides of the plate and the four walls of the hole: ten
    // when every cell pair joins, and the two pairs that share a second edge as well stay apart,
    // because a ring here is simple and their join would walk that edge twice.
    assert_eq!(
        body.face_count(),
        12,
        "cells joined except where the seam would pinch"
    );
    assert!(
        (mass::volume(&body) - 840.0).abs() <= 1e-9,
        "{}",
        mass::volume(&body)
    );
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the mesh closes");
    assert!((mesh_volume(&mesh) - mass::volume(&body)).abs() <= 1e-6);
}

/// After merging, no edge is left joining two faces that lie on one surface: the join is
/// complete, which is the property a caller reads as "the face count is the surface count".
#[test]
fn a_boolean_result_has_no_two_neighbouring_faces_on_one_surface() {
    use cadio_kernel::capability::BooleanOperation;

    let a = box_at(0.0);
    let b = shifted_box();
    for operation in [
        BooleanOperation::Union,
        BooleanOperation::Removal,
        BooleanOperation::Intersection,
    ] {
        let body = merge_faces(
            &combine_bodies(&a, &b, operation, Tolerance::default()).expect("a boolean"),
            Tolerance::default(),
        );
        let mut users: std::collections::BTreeMap<cadio_model::EntityId, Vec<usize>> =
            std::collections::BTreeMap::new();
        for (index, face) in body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .enumerate()
        {
            for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
                users.entry(coedge.edge).or_default().push(index);
            }
        }
        let faces: Vec<&cadio_model::Face> = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .collect();
        // How many edges two faces share: one is a mergeable seam, two is a pinch that stays.
        let shared = |one: usize, other: usize| -> usize {
            let edges = |index: usize| -> std::collections::BTreeSet<cadio_model::EntityId> {
                faces[index]
                    .loops
                    .iter()
                    .flat_map(|loop_| loop_.coedges.iter())
                    .map(|coedge| coedge.edge)
                    .collect()
            };
            edges(one).intersection(&edges(other)).count()
        };
        for (edge, indices) in users {
            let [one, other] = indices[..] else {
                continue;
            };
            if one == other || shared(one, other) != 1 {
                continue;
            }
            let (Some(first), Some(second)) = (
                faces.get(one).and_then(|face| body.surface(face.surface)),
                faces.get(other).and_then(|face| body.surface(face.surface)),
            ) else {
                continue;
            };
            let same = match (first, second) {
                (
                    cadio_model::SurfaceDef::Plane {
                        origin: a,
                        normal: n,
                    },
                    cadio_model::SurfaceDef::Plane {
                        origin: b,
                        normal: m,
                    },
                ) => {
                    let d = cadio_model::Vector3::new(b.x - a.x, b.y - a.y, b.z - a.z);
                    (n.x * m.x + n.y * m.y + n.z * m.z).abs() > 1.0 - 1e-9
                        && (d.x * n.x + d.y * n.y + d.z * n.z).abs() < 1e-6
                }
                _ => false,
            };
            assert!(
                !same,
                "edge {edge:?} still joins two faces on one surface ({one} and {other})"
            );
        }
    }
}

/// A box whose profile is centred on `origin`: the same box the other helpers build, moved.
fn box_near(origin: Point3) -> cadio_model::Body {
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            origin,
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

/// The second box of the overlapping pair, moved by the same offset as [`box_near`].
fn shifted_box_near(offset: Vector3) -> cadio_model::Body {
    box_near(Point3::new(5.0 + offset.x, 5.0 + offset.y, 2.5 + offset.z))
}

/// An L-shaped prism with its profile translated by `offset`.
fn l_prism_near(offset: Vector3) -> cadio_model::Body {
    let outline = cadio_model::Profile::polyline(&[
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(20.0, 0.0),
        cadio_model::Point2::new(20.0, 6.0),
        cadio_model::Point2::new(6.0, 6.0),
        cadio_model::Point2::new(6.0, 12.0),
        cadio_model::Point2::new(0.0, 12.0),
    ])
    .expect("an L");
    extrude_on(
        &outline,
        Plane::new(
            Point3::new(offset.x, offset.y, offset.z),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("an L prism")
}

/// The topology counts a body carries, as one comparable row.
fn counts(body: &cadio_model::Body) -> (usize, usize, usize, usize) {
    (
        body.shells.len(),
        body.face_count(),
        body.vertices.len(),
        body.edges.len(),
    )
}

/// A translation by a fraction of the tolerance must not change the solid: the welding used to
/// round coordinates onto an integer bucket grid, so a vertex sitting on a half-integer tolerance
/// multiple split from the vertex it shares a point with, and the answer depended on where the
/// body stood in space.
#[test]
fn a_boolean_is_the_same_solid_translated_by_a_fraction_of_the_tolerance() {
    let linear = Tolerance::default().linear;
    let offsets = [
        Vector3::new(0.0, 0.0, 0.0),
        Vector3::new(0.5 * linear, 0.5 * linear, 0.5 * linear),
        Vector3::new(0.37 * linear, 0.37 * linear, 0.37 * linear),
        Vector3::new(-0.5 * linear, -0.5 * linear, -0.5 * linear),
    ];
    let cases: [(BooleanOperation, f64); 3] = [
        (BooleanOperation::Union, 1812.5),
        (BooleanOperation::Removal, 812.5),
        (BooleanOperation::Intersection, 187.5),
    ];
    let mut reference: Option<[(usize, usize, usize, usize); 3]> = None;
    for offset in offsets {
        let a = box_near(Point3::new(offset.x, offset.y, offset.z));
        let b = shifted_box_near(offset);
        let mut rows = [(0usize, 0usize, 0usize, 0usize); 3];
        for (index, (operation, expected)) in cases.iter().enumerate() {
            let body = combine_bodies(&a, &b, *operation, Tolerance::default())
                .unwrap_or_else(|error| panic!("{operation:?} at {offset:?}: {error:?}"));
            cadio_kernel::validate::validate(&body)
                .unwrap_or_else(|error| panic!("{operation:?} at {offset:?}: {error:?}"));
            assert!(
                (mass::volume(&body) - expected).abs() <= 1e-9,
                "{operation:?} at {offset:?} is {:.17} against {expected}",
                mass::volume(&body)
            );
            let joined = merge_faces(&body, Tolerance::default());
            cadio_kernel::validate::validate(&joined)
                .unwrap_or_else(|error| panic!("merged {operation:?} at {offset:?}: {error:?}"));
            assert!(
                (mass::volume(&joined) - expected).abs() <= 1e-9,
                "the join moves no material at {offset:?}"
            );
            // The join is a topological edit: it joins cells, and the joined counts are what the
            // untranslated run has to reproduce.
            assert!(
                joined.face_count() <= body.face_count(),
                "{operation:?} at {offset:?}: joining cannot add a face"
            );
            rows[index] = counts(&joined);
        }
        match &reference {
            Some(first) => assert_eq!(&rows, first, "the counts moved at {offset:?}"),
            None => reference = Some(rows),
        }
    }
}

/// The same translation invariance through a concave body, whose cells are not all quads.
#[test]
fn a_concave_boolean_is_the_same_solid_translated_by_a_fraction_of_the_tolerance() {
    let linear = Tolerance::default().linear;
    let offsets = [
        Vector3::new(0.0, 0.0, 0.0),
        Vector3::new(0.5 * linear, 0.5 * linear, 0.5 * linear),
        Vector3::new(0.37 * linear, 0.37 * linear, 0.37 * linear),
    ];
    let mut reference: Option<[(usize, usize, usize, usize); 3]> = None;
    for offset in offsets {
        let prism = l_prism_near(offset);
        let tool = {
            let plane = Plane::new(
                Point3::new(5.0 + offset.x, 5.0 + offset.y, 2.5 + offset.z),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            );
            extrude_on(
                &Profile::rectangle(8.0, 8.0),
                plane,
                Limit::offset(5.0),
                Limit::offset(5.0),
                Tolerance::default(),
            )
            .expect("a box")
        };
        let cases = [
            (BooleanOperation::Union, 3210.0),
            (BooleanOperation::Removal, 2570.0),
            (BooleanOperation::Intersection, 550.0),
        ];
        let mut rows = [(0usize, 0usize, 0usize, 0usize); 3];
        for (index, (operation, expected)) in cases.iter().enumerate() {
            let body = combine_bodies(&prism, &tool, *operation, Tolerance::default())
                .unwrap_or_else(|error| panic!("{operation:?} at {offset:?}: {error:?}"));
            cadio_kernel::validate::validate(&body)
                .unwrap_or_else(|error| panic!("{operation:?} at {offset:?}: {error:?}"));
            assert!(
                (mass::volume(&body) - expected).abs() <= 1e-9,
                "{operation:?} at {offset:?} is {:.17} against {expected}",
                mass::volume(&body)
            );
            rows[index] = counts(&body);
        }
        match &reference {
            Some(first) => assert_eq!(&rows, first, "the counts moved at {offset:?}"),
            None => reference = Some(rows),
        }
    }
}

/// A plate cut by several tools in sequence, then joined: every coplanar neighbour the merge joins
/// keeps the body a solid, keeps the volume, and the journal counts exactly the faces that became
/// one.
#[test]
fn a_plate_with_many_holes_merges_every_coplanar_neighbour() {
    let tolerance = Tolerance::default();
    let plate = {
        let plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::rectangle(30.0, 20.0),
            plane,
            Limit::offset(2.0),
            Limit::offset(2.0),
            tolerance,
        )
        .expect("a plate")
    };
    let mut body = plate;
    for x in [-9.0, 0.0, 9.0] {
        let hole = {
            let plane = Plane::new(
                Point3::new(x, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            );
            extrude_on(
                &Profile::rectangle(4.0, 4.0),
                plane,
                Limit::offset(10.0),
                Limit::offset(10.0),
                tolerance,
            )
            .expect("a hole tool")
        };
        body = combine_bodies(&body, &hole, BooleanOperation::Removal, tolerance)
            .unwrap_or_else(|error| panic!("the hole at {x} was refused: {error:?}"));
        cadio_kernel::validate::validate(&body).expect("the plate with its holes");
    }
    let cells = body.face_count();
    let (joined, journal) = cadio_kernel::solid_boolean::merge_faces_journalled(&body, tolerance);
    cadio_kernel::validate::validate(&joined).expect("the joined plate is a solid");
    let expected = 30.0 * 20.0 * 4.0 - 3.0 * 4.0 * 4.0 * 4.0;
    assert!(
        (mass::volume(&joined) - expected).abs() <= 1e-9,
        "the plate with three holes is {:.17}",
        mass::volume(&joined)
    );
    assert!(
        joined.face_count() < cells,
        "the coplanar cells are joined: {} against {cells}",
        joined.face_count()
    );
    let merges: Vec<_> = journal
        .changes()
        .iter()
        .filter(|change| matches!(change, cadio_model::TopologyChange::Merged { .. }))
        .collect();
    assert_eq!(
        merges.len(),
        cells - joined.face_count(),
        "each merge removes exactly one face"
    );
    for change in merges {
        let cadio_model::TopologyChange::Merged { from, into } = change else {
            continue;
        };
        assert_eq!(from.len(), 2, "a merge joins a pair");
        assert!(
            from.contains(into),
            "the survivor is one of the pair that became one"
        );
    }
    // A second run is the same run: the merge is deterministic.
    let (again, _) = cadio_kernel::solid_boolean::merge_faces_journalled(&body, tolerance);
    assert_eq!(
        serde_json::to_string(&joined).expect("a body is JSON"),
        serde_json::to_string(&again).expect("a body is JSON")
    );
}

/// Two runs of the same boolean are byte-for-byte the same body: deterministic ordering, no hash
/// order anywhere.
#[test]
fn two_runs_of_a_boolean_are_the_same_body() {
    let a = box_at(0.0);
    let b = shifted_box();
    for operation in [
        BooleanOperation::Union,
        BooleanOperation::Removal,
        BooleanOperation::Intersection,
    ] {
        let one = combine_bodies(&a, &b, operation, Tolerance::default()).expect("a boolean");
        let two = combine_bodies(&a, &b, operation, Tolerance::default()).expect("a boolean");
        let one = merge_faces(&one, Tolerance::default());
        let two = merge_faces(&two, Tolerance::default());
        assert_eq!(
            serde_json::to_string(&one).expect("a body is JSON"),
            serde_json::to_string(&two).expect("a body is JSON"),
            "{operation:?} is not the same body twice"
        );
    }
}

/// A face on one body is cut only by a face of the other body that reaches it. A plane is not a
/// face: the second box's top and bottom planes cross this face, but the faces themselves are far
/// away in y, so they must not subdivide it.
#[test]
fn a_face_far_from_the_other_body_is_not_subdivided() {
    let a = box_at(0.0);
    let b = shifted_box();
    let union =
        combine_bodies(&a, &b, BooleanOperation::Union, Tolerance::default()).expect("a union");
    // The first box's y = -5 face runs over x and z; the second box stands over y 0..10.
    let far_face: Vec<&cadio_model::Face> = union
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .filter(|face| match union.surface(face.surface) {
            Some(cadio_model::SurfaceDef::Plane { origin, normal }) => {
                (normal.y + 1.0).abs() <= 1e-9 && (origin.y + 5.0).abs() <= 1e-9
            }
            _ => false,
        })
        .collect();
    assert_eq!(far_face.len(), 1, "the far face stayed one cell");
    // A T-junction the nearer cuts leave behind may add a vertex on one of its sides, but the
    // ring is still the four-sided face, not the pieces a far plane would have cut it into.
    assert!(
        far_face[0].loops[0].coedges.len() >= 4,
        "the far face kept its ring: {}",
        far_face[0].loops[0].coedges.len()
    );
}

fn analytic_sphere(centre: Point3, radius: f64) -> cadio_model::Body {
    use cadio_model::{
        Body, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Sense, Shell, SurfaceDef,
        SurfaceRef, Vertex,
    };
    let mut b = Builder::new();
    let v = b.id();
    let e = b.id();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell { faces: Vec::new() }],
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

#[test]
fn combine_bodies_unifies_curved_and_chained_booleans_deterministically() {
    let tol = Tolerance::default();
    let block = box_at(0.0);
    let sphere = analytic_sphere(Point3::new(0.0, 0.0, 5.0), 3.0);

    // 1. Box U Sphere (half-sphere protruding from z = 5 top face).
    let box_union_sphere =
        combine_bodies(&block, &sphere, BooleanOperation::Union, tol).expect("Box U Sphere");
    cadio_kernel::validate::validate(&box_union_sphere).expect("Box U Sphere validates");
    let mesh_bus = cadio_kernel::tessellate::tessellate(&box_union_sphere, tol).expect("mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh_bus));
    let expected_bus = 1000.0 + 18.0 * std::f64::consts::PI;
    assert!(
        (mass::volume(&box_union_sphere) - expected_bus).abs() < 1e-2,
        "Box U Sphere volume {} != {}",
        mass::volume(&box_union_sphere),
        expected_bus
    );

    // 2. Box \ Cylinder (through-hole).
    let cyl_through = extrude(
        &Profile::circle(2.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("through cylinder");
    let box_minus_cyl =
        combine_bodies(&block, &cyl_through, BooleanOperation::Removal, tol).expect("Box \\ Cyl");
    cadio_kernel::validate::validate(&box_minus_cyl).expect("Box \\ Cyl validates");
    let mesh_bmc = cadio_kernel::tessellate::tessellate(&box_minus_cyl, tol).expect("mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh_bmc));
    let expected_bmc = 1000.0 - 40.0 * std::f64::consts::PI;
    assert!(
        (mass::volume(&box_minus_cyl) - expected_bmc).abs() < 1e-6,
        "Box \\ Cyl volume {} != {}",
        mass::volume(&box_minus_cyl),
        expected_bmc
    );

    // 3. Chained (Box U Sphere) \ Cylinder (sphere r=2 at z=5, drill r=1 at x=3.5).
    let small_sphere = analytic_sphere(Point3::new(0.0, 0.0, 5.0), 2.0);
    let drill = extrude_on(
        &Profile::circle(1.0),
        Plane::new(
            Point3::new(3.5, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("drill cylinder");
    let run_chain = || {
        let step1 = combine_bodies(&block, &small_sphere, BooleanOperation::Union, tol)
            .expect("step1 Box U Sphere");
        combine_bodies(&step1, &drill, BooleanOperation::Removal, tol)
            .expect("step2 (Box U Sphere) \\ Cylinder")
    };
    let chained_a = run_chain();
    let chained_b = run_chain();
    cadio_kernel::validate::validate(&chained_a).expect("chained validates");
    let mesh_chain = cadio_kernel::tessellate::tessellate(&chained_a, tol).expect("mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh_chain));
    let expected_chain = 1000.0 + (16.0 / 3.0) * std::f64::consts::PI - 10.0 * std::f64::consts::PI;
    assert!(
        (mass::volume(&chained_a) - expected_chain).abs() < 1e-2,
        "chained volume {} != {}",
        mass::volume(&chained_a),
        expected_chain
    );
    assert_eq!(chained_a.face_count(), chained_b.face_count());
    assert_eq!(chained_a.edges.len(), chained_b.edges.len());
    assert_eq!(chained_a.vertices.len(), chained_b.vertices.len());
    assert_eq!(
        mass::volume(&chained_a).to_bits(),
        mass::volume(&chained_b).to_bits()
    );
}

#[test]
fn rational_nurbs_edge_box_and_unused_surfaces_combine_without_panicking() {
    let tol = Tolerance::default();
    // 1. Box with planar faces and a rational degree-2 NURBS straight edge (like 48_nurbs_rational_edge_box.step).
    let mut nurbs_edge_box = box_at(0.0);
    let edge0 = nurbs_edge_box.edges[0].clone();
    let p0 = nurbs_edge_box.vertex(edge0.vertices[0]).unwrap().point;
    let p1 = nurbs_edge_box.vertex(edge0.vertices[1]).unwrap().point;
    let mid = Point3::new(
        0.5 * (p0.x + p1.x),
        0.5 * (p0.y + p1.y),
        0.5 * (p0.z + p1.z),
    );
    let rat_curve = cadio_model::NurbsCurve::new(
        2,
        vec![p0, mid, p1],
        vec![1.0, 1.5, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("rational straight NURBS edge");
    nurbs_edge_box.curves[edge0.curve.0] = cadio_model::CurveDef::Nurbs(rat_curve);

    let tool = shifted_box();
    for (op, expected) in [
        (BooleanOperation::Union, 1812.5),
        (BooleanOperation::Removal, 812.5),
        (BooleanOperation::Intersection, 187.5),
    ] {
        let out = combine_bodies(&nurbs_edge_box, &tool, op, tol)
            .unwrap_or_else(|e| panic!("rational NURBS edge box {op:?} failed: {e}"));
        cadio_kernel::validate::validate(&out).expect("valid solid");
        let mesh = cadio_kernel::tessellate::tessellate(&out, tol).expect("mesh");
        assert!(cadio_kernel::tessellate::is_closed(&mesh), "{op:?} closes");
        assert!(
            (mass::volume(&out) - expected).abs() <= 1e-4,
            "{op:?} volume {} != {expected}",
            mass::volume(&out)
        );
    }

    // 2. Box with unused non-planar surface / non-line curve in its tables (not referenced by any shell face/coedge).
    let mut unused_surface_box = box_at(0.0);
    unused_surface_box
        .surfaces
        .push(cadio_model::SurfaceDef::Cylinder {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            radius: 3.0,
        });
    unused_surface_box
        .curves
        .push(cadio_model::CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            3.0,
        ));
    let out_unused = combine_bodies(&unused_surface_box, &tool, BooleanOperation::Union, tol)
        .expect("unused surfaces should not break planar fast-path");
    cadio_kernel::validate::validate(&out_unused).expect("valid solid with unused surfaces");
    assert!((mass::volume(&out_unused) - 1812.5).abs() <= 1e-9);
}

#[test]
fn chained_curved_boolean_propagates_journal_across_steps() {
    use cadio_kernel::cell_tracker::CellTracker;
    use cadio_kernel::fuse::general_fuse;
    use cadio_model::{Sense, SurfaceDef, TopologyChange};
    use std::collections::BTreeSet;

    let tol = Tolerance::default();
    let block = box_at(0.0);
    let dome = analytic_sphere(Point3::new(0.0, 0.0, 5.0), 2.0);
    let drill = extrude_on(
        &Profile::circle(1.0),
        Plane::new(
            Point3::new(3.5, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("off-center drill");

    let bottom_z_neg5 = block
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                block.surface(f.surface),
                Some(SurfaceDef::Plane { origin, normal })
                    if {
                        let eff = match f.sense {
                            Sense::Forward => *normal,
                            Sense::Reversed => *normal * -1.0,
                        };
                        eff.z < -0.99 && (origin.z + 5.0).abs() < 1e-6
                    }
            )
        })
        .expect("bottom face")
        .id;

    let ab = general_fuse(&block, &dome, BooleanOperation::Union, tol).expect("box U sphere");
    assert!(
        ab.journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Split { from, .. } if *from == bottom_z_neg5)),
        "curved union journal must trace bottom face"
    );

    let abc = general_fuse(&ab.body, &drill, BooleanOperation::Removal, tol)
        .expect("(box U sphere) \\ drill");
    cadio_kernel::validate::validate(&abc.body).expect("chained curved boolean validates");

    let expected_vol =
        1000.0 + (2.0 / 3.0) * std::f64::consts::PI * 8.0 - 10.0 * std::f64::consts::PI;
    assert!(
        (mass::volume(&abc.body) - expected_vol).abs() < 1e-2,
        "volume {} != {expected_vol}",
        mass::volume(&abc.body)
    );

    let mut tracker = CellTracker::new();
    tracker.push_journal_with_bodies(&ab.journal, &block, &ab.body);
    tracker.push_journal_with_bodies(&abc.journal, &ab.body, &abc.body);

    let abc_faces: BTreeSet<_> = abc
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id)
        .collect();
    let bottom_final = tracker.equivalent_cells(bottom_z_neg5);
    assert_eq!(bottom_final.len(), 1);
    assert!(abc_faces.contains(&bottom_final[0]));
    assert_eq!(tracker.origin_cells(bottom_final[0]), vec![bottom_z_neg5]);
}
