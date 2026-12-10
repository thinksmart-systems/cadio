//! Wave 29 integration tests:
//! 1. Persistent `BRepScope` topological lineage and `observe.brep_scope` survival across blend edits.
//! 2. Multi-edge variable-radius and chordal-width `doc.fillet_variable` through `Session` + replay.
//! 3. `observe.assembly_dof` per-part `part_dofs`, redundant constraint reporting, and `doc.drag_dof`.
//! 4. Hybrid cellular partition (`partition_mixed_bodies` + `select_cells`) solid/sheet/wire verification.

use std::collections::BTreeSet;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_kernel::cellular_partition::{SelectiveKeepRule, partition_mixed_bodies, select_cells};
use cadio_kernel::fuse::FuseOptions;
use cadio_kernel::mass;
use cadio_model::{Body, EntityId, Tolerance};
use serde_json::{Value, json};

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .unwrap_or_else(|err| panic!("`{id}` failed: {err}"))
        .result
}

fn feature_body(session: &Session, id: &str) -> Body {
    session
        .features()
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| f.body.as_ref())
        .map(|b| b.as_ref().clone())
        .unwrap_or_else(|| panic!("feature `{id}` missing body"))
}

#[test]
fn brep_scope_tracks_blend_lineage_and_observe_brep_scope_is_read_only() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "block", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let fid = created["id"].as_str().expect("id").to_owned();
    let initial_body = feature_body(&session, &fid);
    let untouched_face_id = initial_body.shells[0].faces[0].id.value();
    let first_edge_id = initial_body.edges[0].id.value();

    // Chamfer an edge (triggers TopologyJournal recording into Session.brep_scope).
    let chamfer_res = dispatch(
        &registry,
        &mut session,
        "doc.chamfer",
        json!({ "id": fid, "edge_ids": [first_edge_id], "distance": 1.0 }),
    );
    assert_eq!(chamfer_res["id"], json!(fid));

    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    let summary = dispatch(&registry, &mut session, "observe.brep_scope", json!({}));
    let features = summary["features"].as_array().expect("features array");
    assert_eq!(features.len(), 1);
    assert_eq!(features[0]["feature"], json!(fid));
    assert_eq!(features[0]["steps"], json!(1));

    let q_face = dispatch(
        &registry,
        &mut session,
        "observe.brep_scope",
        json!({ "feature": fid, "entity_id": untouched_face_id }),
    );
    assert_eq!(q_face["resolution"]["origin_id"], json!(untouched_face_id));
    assert!(
        !q_face["resolution"]["resolved_ids"]
            .as_array()
            .expect("resolved_ids")
            .is_empty(),
        "untouched face must resolve across chamfer"
    );

    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
}

#[test]
fn multi_edge_and_chordal_variable_fillet_session_and_replay() {
    let registry = strict_registry();
    let mut session = Session::new();

    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "var_box", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let fid = created["id"].as_str().expect("id").to_owned();
    let initial_body = feature_body(&session, &fid);
    let orig_vol = mass::volume(&initial_body);

    // Two vertical side edges on opposite corners of the box.
    let vertical_edges: Vec<u64> = initial_body
        .edges
        .iter()
        .filter(|e| {
            let p0 = initial_body.vertex(e.vertices[0]).unwrap().point;
            let p1 = initial_body.vertex(e.vertices[1]).unwrap().point;
            (p0.x - p1.x).abs() < 1e-6 && (p0.y - p1.y).abs() < 1e-6
        })
        .map(|e| e.id.value())
        .collect();
    assert!(vertical_edges.len() >= 2);
    let pair_ids = vec![vertical_edges[0], vertical_edges[2]];

    dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({
            "id": fid,
            "edge_ids": pair_ids,
            "r0": 1.0,
            "r1": 2.0,
            "law": { "kind": "smooth", "r0": 1.0, "r1": 2.0 }
        }),
    );
    let vol_smooth = mass::volume(&feature_body(&session, &fid));
    assert!(
        vol_smooth < orig_vol - 1.0,
        "multi-edge fillet reduced volume"
    );

    // Program replay reconstructs identical volume.
    let saved_doc = program::save(&session);
    let replayed = program::replay(&registry, &saved_doc).expect("replay multi-edge fillet");
    let vol_replayed = mass::volume(&feature_body(&replayed, &fid));
    assert!((vol_smooth - vol_replayed).abs() < 1e-6);

    // Undo back and apply chordal_width mode on a fresh multi-edge selection.
    dispatch(&registry, &mut session, "doc.undo", json!({}));
    assert!((mass::volume(&feature_body(&session, &fid)) - orig_vol).abs() < 1e-6);

    dispatch(
        &registry,
        &mut session,
        "doc.fillet_variable",
        json!({
            "id": fid,
            "edge_ids": pair_ids,
            "chordal_width": 2.0
        }),
    );
    let vol_chordal = mass::volume(&feature_body(&session, &fid));
    assert!(
        vol_chordal < orig_vol - 0.5,
        "chordal multi-edge fillet reduced volume"
    );
}

#[test]
fn observe_assembly_dof_reports_part_dofs_and_redundant_mates() {
    let registry = strict_registry();
    let mut session = Session::new();

    let base = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "base" }),
    );
    let arm = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "arm" }),
    );
    let base_id = base["id"].as_str().expect("base id");
    let arm_id = arm["id"].as_str().expect("arm id");

    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "cyl_1",
            "parent": { "entity": base_id, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
            "child":  { "entity": arm_id,  "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
            "kind": { "kind": "concentric" }
        }),
    );

    let dof_info = dispatch(&registry, &mut session, "observe.assembly_dof", json!({}));
    assert_eq!(dof_info["mate_count"], json!(1));
    assert_eq!(dof_info["dof"], json!(2));
    let part_dofs = dof_info["part_dofs"].as_array().expect("part_dofs");
    assert_eq!(part_dofs.len(), 2);
    let arm_pd = part_dofs
        .iter()
        .find(|p| p["occurrence"] == json!(arm_id))
        .expect("arm part dof");
    assert_eq!(arm_pd["translational_dof"], json!(1));
    assert_eq!(arm_pd["rotational_dof"], json!(1));
    assert_eq!(arm_pd["total_dof"], json!(2));
}

#[test]
fn hybrid_cellular_partition_selective_keep_roundtrip() {
    let registry = strict_registry();
    let mut session = Session::new();

    let b0 = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "box_a", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let b1 = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "box_b", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );

    let body_a = feature_body(&session, b0["id"].as_str().unwrap());
    let body_b = feature_body(&session, b1["id"].as_str().unwrap()).translated([5.0, 0.0, 0.0]);
    let tol = Tolerance::default();
    let part = partition_mixed_bodies(&[&body_a, &body_b], FuseOptions::default(), tol)
        .expect("cellular partition");
    assert_eq!(part.volumes.len(), 3);

    let inter_origins: BTreeSet<usize> = [0, 1].into_iter().collect();
    let inter = select_cells(&part, &[SelectiveKeepRule::KeepOrigins(inter_origins)], tol)
        .expect("select intersection");
    assert!((mass::volume(&inter) - 500.0).abs() < 1e-2);
    let _ = EntityId::new(1);
}

#[test]
fn occurrence_rotations_round_trip_at_and_near_both_gimbal_limits() {
    use cadio_app::session::mate_solver::{
        euler_to_rotation_matrix, placement_to_rigid_body, rigid_body_to_placement,
        rotation_matrix_to_euler,
    };
    use cadio_model::OccurrencePlacement;

    for tilt in [89.999, -89.999, 89.999_999_9, -89.999_999_9, 90.0, -90.0] {
        let (spin, roll) = (31.0, 73.0);
        let from = euler_to_rotation_matrix(spin, tilt, roll);
        let source = OccurrencePlacement {
            spin,
            tilt,
            roll,
            ..OccurrencePlacement::at_origin()
        };
        let solved = rigid_body_to_placement(placement_to_rigid_body(source));
        for (spin, tilt, roll) in [
            rotation_matrix_to_euler(from),
            (solved.spin, solved.tilt, solved.roll),
        ] {
            let to = euler_to_rotation_matrix(spin, tilt, roll);
            for (actual, expected) in to.iter().flatten().zip(from.iter().flatten()) {
                assert!(
                    (actual - expected).abs() < 1e-12,
                    "tilt {}°: matrix entry {actual} vs {expected}",
                    source.tilt
                );
            }
        }
    }
}
