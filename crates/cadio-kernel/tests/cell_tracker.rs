//! Lineage across the steps a part actually goes through: a box, a slot cut through it, a chamfer on a
//! corner, and the same part rebuilt at a new parameter.
//!
//! The bodies are the kernel's own; the journals are the ones its operators emit, with one addition
//! the test states itself: where the fuse records only that it created and deleted cells, the caller
//! that knows the pre-image appends the split it can prove from geometry.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeSet;

use cadio_kernel::blend::chamfer_edges;
use cadio_kernel::boolean::cut_journalled;
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::cell_tracker::{CellKind, CellSignature, CellTracker, CurveKind, signatures_of};
use cadio_kernel::direct::{delete_faces_journalled, offset_faces_journalled};
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::shell::shell_journalled;
use cadio_kernel::solid_boolean::merge_faces_journalled;
use cadio_kernel::{Limit, extrude, extrude_on, mass};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Body, EntityId, Plane, Point3, Profile, Sense, SurfaceDef, Tolerance, TopologyChange,
    TopologyJournal, Vector3,
};

fn block(height: f64) -> Body {
    extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(height / 2.0),
        Limit::offset(height / 2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

/// A prism 4 wide in x, deeper and taller than the plate, so a removal of it leaves a slot that runs
/// through both the plate's top and its bottom.
fn slot_tool() -> Body {
    extrude(
        &Profile::rectangle(4.0, 24.0),
        Limit::offset(12.0),
        Limit::offset(12.0),
        Tolerance::default(),
    )
    .expect("a slot tool")
}

fn box_at(x: f64) -> Body {
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(x, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

fn axis_x() -> Vector3 {
    Vector3::new(1.0, 0.0, 0.0)
}

fn axis_z() -> Vector3 {
    Vector3::new(0.0, 0.0, 1.0)
}

fn axis_neg_x() -> Vector3 {
    Vector3::new(-1.0, 0.0, 0.0)
}

/// The faces of `body` on the plane `offset` along `axis`, facing the way `axis` runs — so `axis` is the
/// outward normal the caller expects, and `offset` is measured along it.
fn faces_facing(body: &Body, axis: Vector3, offset: f64) -> Vec<EntityId> {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| match body.surface(face.surface) {
            Some(SurfaceDef::Plane { origin, normal }) => {
                let outward = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => Vector3::new(-normal.x, -normal.y, -normal.z),
                };
                let standing = Vector3::new(origin.x, origin.y, origin.z);
                outward.dot(axis) > 0.9 && (axis.dot(standing) - offset).abs() < 1e-9
            }
            _ => false,
        })
        .map(|face| face.id)
        .collect()
}

fn faces(body: &Body) -> Vec<EntityId> {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.id)
        .collect()
}

fn only(mut ids: Vec<EntityId>) -> EntityId {
    assert_eq!(ids.len(), 1, "expected one cell, found {ids:?}");
    ids.remove(0)
}

/// A vertical corner of a cut body whose identity names none of `avoid`.
///
/// A fuse mints its own numbers from its own sequence, so one number can name a cell of the input and a
/// different cell of the result. Choosing a corner that names nothing of the part before it is what
/// keeps the steps' answers apart, since a step's lineage is stated in that step's own numbering.
fn free_corner(body: &Body, avoid: &[EntityId]) -> (f64, f64) {
    for (x, y) in [(-10.0, -10.0), (10.0, -10.0), (-10.0, 10.0), (10.0, 10.0)] {
        if !avoid.contains(&vertical_edge(body, x, y)) {
            return (x, y);
        }
    }
    panic!("every corner's identity names a cell of the part before it");
}

/// The range in x the face's own corners stand in.
fn x_span(body: &Body, face: EntityId) -> (f64, f64) {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for shell in &body.shells {
        for held in &shell.faces {
            if held.id != face {
                continue;
            }
            for vertex in held
                .loops
                .iter()
                .flat_map(|loop_| &loop_.coedges)
                .filter_map(|coedge| body.edge(coedge.edge))
                .flat_map(|edge| edge.vertices)
                .filter_map(|id| body.vertex(id))
            {
                low = low.min(vertex.point.x);
                high = high.max(vertex.point.x);
            }
        }
    }
    assert!(low <= high, "the face states corners");
    (low, high)
}

/// The edge running vertically through (`x`, `y`).
fn vertical_edge(body: &Body, x: f64, y: f64) -> EntityId {
    for edge in &body.edges {
        let (Some(from), Some(to)) = (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
        else {
            continue;
        };
        let at = |point: Point3| (point.x - x).abs() < 1e-9 && (point.y - y).abs() < 1e-9;
        if at(from.point) && at(to.point) && (from.point.z - to.point.z).abs() > 1.0 {
            return edge.id;
        }
    }
    panic!("no vertical edge at ({x}, {y})");
}

fn edge_between_points(body: &Body, from: Point3, to: Point3) -> EntityId {
    for edge in &body.edges {
        let (Some(start), Some(end)) =
            (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
        else {
            continue;
        };
        let matches = |one: Point3, two: Point3| {
            (start.point.distance(one) < 1e-9 && end.point.distance(two) < 1e-9)
                || (start.point.distance(two) < 1e-9 && end.point.distance(one) < 1e-9)
        };
        if matches(from, to) {
            return edge.id;
        }
    }
    panic!("no edge between {from:?} and {to:?}");
}

fn signature(body: &Body, id: EntityId) -> CellSignature {
    signatures_of(body, &[id])
        .remove(&id)
        .expect("the body holds the cell")
}

#[test]
fn a_cut_a_chamfer_and_a_rebuild_keep_the_lineage_of_every_cell() {
    let plate = block(10.0);
    let top = only(faces_facing(&plate, axis_z(), 5.0));
    let right = only(faces_facing(&plate, axis_x(), 10.0));
    let left = only(faces_facing(&plate, axis_neg_x(), 10.0));

    // Step one: the slot. The fuse records the cells it created; the top face it severed in two is a
    // split, which the caller that knows the pre-image states.
    let cut = general_fuse(
        &plate,
        &slot_tool(),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("the slot cuts through the plate");
    assert!(
        (mass::volume(&cut.body) - 3200.0).abs() < 1e-6,
        "the slot removes 800 of the plate's 4000: {}",
        mass::volume(&cut.body)
    );
    let halves = faces_facing(&cut.body, axis_z(), 5.0);
    assert_eq!(halves.len(), 2, "the slot severs the top face in two");
    let tracker = CellTracker::default();
    let expected = signature(&plate, top);
    for order in [[halves[0], halves[1]], [halves[1], halves[0]]] {
        assert_eq!(
            tracker.disambiguate_cell(&order, &cut.body, &expected),
            None
        );
    }
    let right_now = only(faces_facing(&cut.body, axis_x(), 10.0));
    let left_now = only(faces_facing(&cut.body, axis_neg_x(), 10.0));
    let (corner_x, corner_y) = free_corner(&cut.body, &[top, right, left]);
    let corner_now = vertical_edge(&cut.body, corner_x, corner_y);

    // The fuse records that it created and deleted cells, not which created cell replaced which deleted
    // one. A caller that knows the pre-image states it: the top face was severed into two halves, and a
    // cell the slot did not touch became the one cell that stands where it stood.
    let mut cut_journal = cut.journal.clone();
    cut_journal.split(top, halves);
    for (was, now) in [(right, right_now), (left, left_now)] {
        cut_journal.split(was, vec![now]);
    }

    let mut tracked = CellTracker::new();
    tracked.push_journal_with_bodies(&cut_journal, &plate, &cut.body);

    // Forward: the top face is now its two halves, the left one first because its signature says so.
    let tops = tracked.equivalent_cells(top);
    assert_eq!(tops.len(), 2, "one face became two: {tops:?}");
    let spans: Vec<(f64, f64)> = tops.iter().map(|id| x_span(&cut.body, *id)).collect();
    assert!(
        spans[0].1 <= -2.0 && spans[1].0 >= 2.0,
        "the halves arrive left first: {spans:?}"
    );
    for half in &tops {
        assert_eq!(
            tracked.origin_cells(*half),
            vec![top],
            "the halves trace back to the plate's own top face"
        );
    }

    // Backward and across the cut: a side the slot did not touch is one cell still, under the identity
    // the fuse minted for it, and it traces back to the side the plate had.
    assert_eq!(tracked.equivalent_cells(right), vec![right_now]);
    assert_eq!(
        tracked.absorbed_by(right),
        Some(right_now),
        "one cell replaced the side, which is what a split with one child states"
    );
    assert_eq!(tracked.origin_cells(right_now), vec![right]);
    assert_eq!(tracked.equivalent_cells(left), vec![left_now]);

    // The corner the chamfer will round, unnamed by the step before it.
    assert_eq!(tracked.equivalent_cells(corner_now), vec![corner_now]);

    // An edge re-identified from the lineage of the two faces beside it, not from its own id.
    let shared = tracked.common_edges_of_equivalent_adjacent_faces(top, right, &cut.body);
    assert_eq!(
        shared,
        vec![edge_between_points(
            &cut.body,
            Point3::new(10.0, -10.0, 5.0),
            Point3::new(10.0, 10.0, 5.0),
        )],
        "the top's right half and the right side share one edge"
    );
    assert!(
        tracked
            .common_edges_of_equivalent_adjacent_faces(left, right, &cut.body)
            .is_empty(),
        "two opposite sides share no edge, whatever their equivalents are"
    );

    // Step two: chamfer the corner.
    let blended = chamfer_edges(&cut.body, &[corner_now], 2.0, Tolerance::default())
        .expect("a chamfer on a right angle between two planes");
    assert!(
        (mass::volume(&blended.body) - 3180.0).abs() < 1e-6,
        "the chamfer removes the 2 by 2 wedge along 10: {}",
        mass::volume(&blended.body)
    );
    tracked.push_journal_with_bodies(&blended.journal, &cut.body, &blended.body);

    // A face the chamfer does not touch keeps the identity it had across the step, and the lineage
    // through two steps still names the cells of the body that resulted.
    assert_eq!(tracked.equivalent_cells(right_now), vec![right_now]);
    assert!(faces(&blended.body).contains(&right_now));
    assert_eq!(
        tracked.equivalent_cells(top),
        tops,
        "a chamfer on a vertical corner does not touch the top's halves"
    );

    // The rounded edge is gone rather than absorbed, and the journal says which edge it retired.
    assert!(
        blended
            .journal
            .changes()
            .iter()
            .any(|change| matches!(change, TopologyChange::Deleted { id } if *id == corner_now)),
        "the chamfer states the edge it rounded: {:?}",
        blended.journal.changes()
    );
    assert!(
        tracked.equivalent_cells(corner_now).is_empty(),
        "a rounded edge leaves no equivalent"
    );
    assert_eq!(
        tracked.absorbed_by(corner_now),
        None,
        "gone is not absorbed"
    );

    // Step three: rebuild the part at a taller parameter. A rebuild is a new construction rather than an
    // edit, so the link from the part that was to the part that is now is the one the caller can prove:
    // each top half became the half that stands where it stood.
    let expected = signature(&blended.body, tops[0]);
    let rebuilt_plate = block(14.0);
    let rebuilt_cut = general_fuse(
        &rebuilt_plate,
        &slot_tool(),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("the rebuilt slot cuts through");
    assert!((mass::volume(&rebuilt_cut.body) - 4480.0).abs() < 1e-6);
    let rebuilt_blended = chamfer_edges(
        &rebuilt_cut.body,
        &[vertical_edge(&rebuilt_cut.body, corner_x, corner_y)],
        2.0,
        Tolerance::default(),
    )
    .expect("the rebuilt chamfer");
    assert!(
        (mass::volume(&rebuilt_blended.body) - 4452.0).abs() < 1e-6,
        "the rebuilt part weighs {}",
        mass::volume(&rebuilt_blended.body)
    );
    let rebuilt_tops = faces_facing(&rebuilt_blended.body, axis_z(), 7.0);
    assert_eq!(
        rebuilt_tops.len(),
        2,
        "the rebuild severs its top face in two"
    );

    let found = tracked
        .disambiguate_cell(&rebuilt_tops, &rebuilt_blended.body, &expected)
        .expect("a face of the rebuilt body stands where the left top half stood");
    let span = x_span(&rebuilt_blended.body, found);
    assert!(
        span.1 <= -2.0,
        "the rebuilt left half, not the right one: {span:?}"
    );
    assert!(
        rebuilt_tops.contains(&found),
        "a top half of the rebuilt part"
    );

    let mut rebuild = TopologyJournal::default();
    for half in &tops {
        let was = signature(&blended.body, *half);
        let now = tracked
            .disambiguate_cell(&rebuilt_tops, &rebuilt_blended.body, &was)
            .expect("each top half stands again in the rebuilt part");
        rebuild.split(*half, vec![now]);
    }
    tracked.push_journal_with_bodies(&rebuild, &blended.body, &rebuilt_blended.body);

    let after_rebuild = tracked.equivalent_cells(top);
    assert_eq!(after_rebuild.len(), 2, "still one face became two");
    for cell in &after_rebuild {
        assert!(
            rebuilt_tops.contains(cell),
            "the lineage names cells of the rebuilt body: {cell} is not one of {rebuilt_tops:?}"
        );
    }
    assert_eq!(
        tracked.origin_cells(after_rebuild[0]),
        vec![top],
        "the rebuilt half traces back to the plate's own top face"
    );
}

#[test]
fn a_merge_states_absorption_and_origin_without_bodies() {
    let union = cadio_kernel::fuse::general_fuse_with_options(
        &box_at(0.0),
        &box_at(10.0),
        BooleanOperation::Union,
        cadio_kernel::fuse::FuseOptions {
            simplify_faces: false,
            ..Default::default()
        },
        Tolerance::default(),
    )
    .expect("two boxes sharing a face become one solid")
    .body;
    let (_merged, journal) = merge_faces_journalled(&union, Tolerance::default());
    let merges: Vec<(Vec<EntityId>, EntityId)> = journal
        .changes()
        .iter()
        .filter_map(|change| match change {
            TopologyChange::Merged { from, into } => Some((from.clone(), *into)),
            _ => None,
        })
        .collect();
    // The last join's survivor cannot be joined away by a later one, so it is still the cell that holds
    // the pair, and the other id of the pair is the cell that was absorbed.
    let (from, into) = merges
        .last()
        .cloned()
        .expect("the merge joins coplanar faces into one");
    let absorbed = only(from.iter().copied().filter(|cell| *cell != into).collect());

    let mut tracked = CellTracker::new();
    tracked.push_journal(&journal);

    assert_eq!(
        tracked.equivalent_cells(absorbed),
        vec![into],
        "an absorbed cell is its survivor"
    );
    assert_eq!(tracked.absorbed_by(absorbed), Some(into));
    assert_eq!(
        tracked.equivalent_cells(into),
        vec![into],
        "the survivor is still itself"
    );
    assert_eq!(
        tracked.absorbed_by(into),
        None,
        "the survivor absorbed a cell; nothing absorbed it"
    );

    let joined: Vec<EntityId> = journal
        .changes()
        .iter()
        .filter_map(|change| match change {
            TopologyChange::Merged {
                from,
                into: survivor,
            } if *survivor == into => Some(from.iter().copied()),
            _ => None,
        })
        .flatten()
        .collect::<BTreeSet<EntityId>>()
        .into_iter()
        .collect();
    assert_eq!(
        tracked.origin_cells(into),
        joined,
        "the survivor comes from itself and from every cell joined into it"
    );
    assert_eq!(
        tracked.origin_cells(absorbed),
        vec![absorbed],
        "an absorbed cell is its own origin"
    );
}

#[test]
fn disambiguate_cell_enforces_strict_entity_dimension() {
    let plate = block(10.0);
    let top = only(faces_facing(&plate, axis_z(), 5.0));
    let edge = edge_between_points(
        &plate,
        Point3::new(-10.0, -10.0, 5.0),
        Point3::new(10.0, -10.0, 5.0),
    );
    let edge_sig = signature(&plate, edge);
    let top_sig = signature(&plate, top);
    let tracker = CellTracker::new();

    // A face signature whose centroid happens to coincide with an edge's midpoint must never match an edge or vertex.
    let face_at_edge_mid = CellSignature {
        kind: top_sig.kind,
        normal: top_sig.normal,
        at: edge_sig.at,
        size: top_sig.size,
        adjacent: Vec::new(),
    };
    let edge_and_vertex_ids: Vec<EntityId> = plate
        .edges
        .iter()
        .map(|e| e.id)
        .chain(plate.vertices.iter().map(|v| v.id))
        .collect();
    assert_eq!(
        tracker.disambiguate_cell(&edge_and_vertex_ids, &plate, &face_at_edge_mid),
        None,
        "a Face signature must never match an Edge or Vertex"
    );

    let all_face_ids = faces(&plate);
    assert_eq!(
        tracker.disambiguate_cell(&all_face_ids, &plate, &edge_sig),
        None,
        "an Edge signature must never match a Face"
    );

    let vertex_sig = signature(&plate, plate.vertices[0].id);
    assert_eq!(
        tracker.disambiguate_cell(&all_face_ids, &plate, &vertex_sig),
        None,
        "a Vertex signature must never match a Face"
    );

    // Even when an edge stands closer to `face_at_edge_mid.at` than `top`, only `top` (a Face) is eligible.
    let mixed = vec![edge, top];
    assert_eq!(
        tracker.disambiguate_cell(&mixed, &plate, &face_at_edge_mid),
        Some(top)
    );

    // Similarly, an Edge(Line) signature may match another Edge even if a Face is in `candidates`.
    let edge_expecting_circle = CellSignature {
        kind: CellKind::Edge(CurveKind::Circle),
        ..edge_sig.clone()
    };
    assert_eq!(
        tracker.disambiguate_cell(&[top, edge], &plate, &edge_expecting_circle),
        Some(edge)
    );
}

#[test]
fn chained_cut_offset_shell_and_delete_keep_lineage() {
    let plate = block(10.0);
    let top = only(faces_facing(&plate, axis_z(), 5.0));
    let bottom = only(faces_facing(&plate, Vector3::new(0.0, 0.0, -1.0), 5.0));
    let right = only(faces_facing(&plate, axis_x(), 10.0));

    let cyl = extrude(
        &Profile::circle(3.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("cylinder tool");

    let (cut_body, cut_journal) = cut_journalled(&plate, &cyl).expect("cut_journalled");
    let mut tracker = CellTracker::new();
    tracker.push_journal_with_bodies(&cut_journal, &plate, &cut_body);

    let cut_top = only(tracker.equivalent_cells(top));
    let cut_right = only(tracker.equivalent_cells(right));
    assert_eq!(
        cut_top,
        only(faces_facing(&cut_body, axis_z(), 5.0)),
        "cut_journalled preserves top face lineage"
    );
    assert_eq!(
        cut_right,
        only(faces_facing(&cut_body, axis_x(), 10.0)),
        "cut_journalled preserves right face lineage"
    );

    // Delete the cylindrical hole face and verify its deletion is recorded.
    let cyl_face = cut_body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                cut_body.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .expect("cylindrical hole face")
        .id;
    let (healed_body, del_journal) =
        delete_faces_journalled(&cut_body, &[cyl_face]).expect("delete_faces_journalled");
    let mut del_tracker = tracker.clone();
    del_tracker.push_journal_with_bodies(&del_journal, &cut_body, &healed_body);
    assert!(
        del_tracker.equivalent_cells(cyl_face).is_empty(),
        "deleted hole face has no surviving equivalents"
    );
    assert_eq!(
        only(del_tracker.equivalent_cells(top)),
        cut_top,
        "top face survives hole deletion"
    );

    // Offset the right face outward by 2.0, then shell with top open.
    let (offset_body, offset_journal) =
        offset_faces_journalled(&cut_body, &[cut_right], 2.0).expect("offset_faces_journalled");
    tracker.push_journal_with_bodies(&offset_journal, &cut_body, &offset_body);
    let offset_right = only(tracker.equivalent_cells(right));
    assert_eq!(
        offset_right,
        only(faces_facing(&offset_body, axis_x(), 12.0)),
        "offset_faces_journalled tracks the shifted right face"
    );

    let (shelled_body, shell_journal) = shell_journalled(
        &offset_body,
        &ShellParams {
            id: "body".to_owned(),
            wall: 1.0,
            open: Some("top".to_owned()),
            ..Default::default()
        },
        Tolerance::default(),
    )
    .expect("shell_journalled");
    tracker.push_journal_with_bodies(&shell_journal, &offset_body, &shelled_body);

    assert!(
        tracker.equivalent_cells(top).is_empty(),
        "open top face is deleted by shell_journalled"
    );
    let shelled_bottom = only(tracker.equivalent_cells(bottom));
    assert_eq!(
        shelled_bottom,
        only(faces_facing(
            &shelled_body,
            Vector3::new(0.0, 0.0, -1.0),
            5.0
        )),
        "bottom outer face survives shell_journalled"
    );
    let shelled_right = only(tracker.equivalent_cells(right));
    assert_eq!(
        shelled_right,
        only(faces_facing(&shelled_body, axis_x(), 12.0)),
        "right outer face survives shell_journalled"
    );
}
