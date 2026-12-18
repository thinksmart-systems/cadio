use super::*;
use crate::session::builtin::builtin;
use crate::session::program::{replay, save};
use crate::session::{Registry, UiSnapshot};

#[test]
fn changing_a_fillets_radius_rounds_it_once_rather_than_twice() {
    // A radius row is dragged in steps, and each step runs `doc.fillet` on a body that already
    // carries the fillet the last step put there. Rounding that body's edges again would round
    // the rounds, so the body must be rebuilt from its own recipe instead: one picked edge is
    // one fillet, whatever the radius.
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({
                "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0, "plane": "xz"
            }),
            &mut session,
            &ui,
        )
        .expect("a box on xz");
    let id = session.features()[0].id.clone();
    assert_eq!(session.features()[0].face_count(), Some(6), "a box");

    for radius in [1.0, 2.625, 3.25, 3.875] {
        registry
            .call(
                "doc.fillet",
                serde_json::json!({ "id": id, "edges": [2], "radius": radius }),
                &mut session,
                &ui,
            )
            .unwrap_or_else(|error| panic!("radius {radius}: {error}"));
        let feature = &session.features()[0];
        assert_eq!(
            feature.face_count(),
            Some(7),
            "radius {radius}: one fillet, four flats, two caps"
        );
        assert_eq!(
            feature.fillet.as_ref().map(|fillet| fillet.radius),
            Some(radius)
        );
    }
}

#[test]
fn fillet_g2_produces_validated_body_distinct_from_g1_and_replays() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();

    let mut g1_session = Session::new();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
            &mut g1_session,
            &ui,
        )
        .expect("create body g1");
    let id_g1 = g1_session.features()[0].id.clone();
    registry
        .call(
            "doc.fillet",
            serde_json::json!({ "id": id_g1, "edges": [0], "radius": 2.0, "continuity": "g1" }),
            &mut g1_session,
            &ui,
        )
        .expect("fillet g1");

    let mut g2_session = Session::new();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
            &mut g2_session,
            &ui,
        )
        .expect("create body g2");
    let id_g2 = g2_session.features()[0].id.clone();
    registry
        .call(
            "doc.fillet",
            serde_json::json!({ "id": id_g2, "edges": [0], "radius": 2.0, "continuity": "g2" }),
            &mut g2_session,
            &ui,
        )
        .expect("fillet g2");

    let g1_body = g1_session.features()[0].body.as_ref().expect("g1 body");
    let g2_body = g2_session.features()[0].body.as_ref().expect("g2 body");
    cadio_kernel::validate::validate(g2_body).expect("g2 body valid");
    assert_ne!(
        g1_body.shells, g2_body.shells,
        "G2 blend shells should differ from G1 circular blend shells"
    );

    let document = save(&g2_session);
    let replayed = replay(&registry, &document).expect("replay g2 fillet");
    assert_eq!(
        replayed.features()[0].body.as_ref().map(|b| &b.shells),
        Some(&g2_body.shells),
        "replayed G2 fillet should match original body shells"
    );
}

#[test]
fn fillet_g2_without_edges_rounds_vertical_edges() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("create body");
    let id = session.features()[0].id.clone();
    registry
        .call(
            "doc.fillet",
            serde_json::json!({ "id": id, "radius": 2.0, "continuity": "g2" }),
            &mut session,
            &ui,
        )
        .expect("fillet g2 all vertical edges");
    let body = session.features()[0].body.as_ref().expect("body");
    cadio_kernel::validate::validate(body).expect("valid body");
}

#[test]
fn fillet_variable_g2_produces_validated_body_distinct_from_g1_and_replays() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();

    let mut g1_session = Session::new();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
            &mut g1_session,
            &ui,
        )
        .expect("create body g1");
    let id_g1 = g1_session.features()[0].id.clone();
    registry
        .call(
            "doc.fillet_variable",
            serde_json::json!({ "id": id_g1, "edge": 0, "r0": 1.0, "r1": 2.5 }),
            &mut g1_session,
            &ui,
        )
        .expect("variable fillet g1");

    let mut g2_session = Session::new();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
            &mut g2_session,
            &ui,
        )
        .expect("create body g2");
    let id_g2 = g2_session.features()[0].id.clone();
    registry
        .call(
            "doc.fillet_variable",
            serde_json::json!({ "id": id_g2, "edge": 0, "r0": 1.0, "r1": 2.5, "continuity": "g2" }),
            &mut g2_session,
            &ui,
        )
        .expect("variable fillet g2");

    let g1_body = g1_session.features()[0].body.as_ref().expect("g1 body");
    let g2_body = g2_session.features()[0].body.as_ref().expect("g2 body");
    cadio_kernel::validate::validate(g2_body).expect("g2 body valid");
    assert_ne!(
        g1_body.shells, g2_body.shells,
        "G2 variable blend shells should differ from G1"
    );

    let document = save(&g2_session);
    let replayed = replay(&registry, &document).expect("replay g2 variable fillet");
    assert_eq!(
        replayed.features()[0].body.as_ref().map(|b| &b.shells),
        Some(&g2_body.shells),
        "replayed G2 variable fillet should match original body shells"
    );
}

#[test]
fn fillet_seed_edge_tangent_chain_expands_mixed_analytic_nurbs_and_replays() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Mixed analytic (Line + Circle) G1 closed rim via doc.create_slot
    registry
        .call(
            "doc.create_slot",
            serde_json::json!({ "length": 24.0, "width": 10.0, "height": 8.0 }),
            &mut session,
            &ui,
        )
        .expect("create slot");
    let slot_id = session.features().last().expect("slot feature").id.clone();
    let slot_body = session
        .features()
        .last()
        .and_then(|f| f.body.as_ref())
        .expect("slot body");
    let slot_top_seed = slot_body
        .edges
        .iter()
        .position(|e| {
            matches!(
                slot_body.curve(e.curve),
                Some(cadio_model::CurveDef::Line { .. })
            ) && slot_body
                .curve(e.curve)
                .is_some_and(|c| c.point_at(0.5).z > 3.9)
        })
        .expect("slot top straight edge");
    let slot_obs = registry
        .call(
            "observe.tangent_chain",
            serde_json::json!({
                "id": slot_id,
                "seed_edge": slot_top_seed,
                "angle_tolerance": 1e-4
            }),
            &mut session,
            &ui,
        )
        .expect("observe.tangent_chain slot");
    assert_eq!(
        slot_obs.result["edges"].as_array().map(Vec::len),
        Some(4),
        "slot top G1 chain should propagate across 2 Lines + 2 Circles"
    );
    registry
        .call(
            "doc.fillet",
            serde_json::json!({
                "id": slot_id,
                "seed_edge": slot_top_seed,
                "tangent_chain": true,
                "angle_tolerance": 1e-4,
                "radius": 0.5
            }),
            &mut session,
            &ui,
        )
        .expect("fillet slot G1 tangent chain");
    let filleted_slot = session
        .features()
        .iter()
        .find(|f| f.id == slot_id)
        .and_then(|f| f.body.as_ref())
        .expect("filleted slot body");
    cadio_kernel::validate::validate(filleted_slot).expect("valid filleted slot");
    let slot_mesh = cadio_kernel::tessellate::tessellate(filleted_slot, filleted_slot.tolerance)
        .expect("slot mesh");
    assert!(
        cadio_kernel::tessellate::is_closed(&slot_mesh),
        "filleted slot tangent chain must tessellate watertightly"
    );

    // 2. Mixed analytic + NURBS G1 rim via tapered loft between two slots
    registry
        .call(
            "doc.create_slot",
            serde_json::json!({ "length": 30.0, "width": 12.0, "height": 6.0 }),
            &mut session,
            &ui,
        )
        .expect("create loft base slot");
    let s0_id = session.features().last().expect("s0").id.clone();
    registry
        .call(
            "doc.create_slot",
            serde_json::json!({ "length": 20.0, "width": 8.0, "height": 6.0 }),
            &mut session,
            &ui,
        )
        .expect("create loft top slot");
    let s1_id = session.features().last().expect("s1").id.clone();
    registry
        .call(
            "doc.loft",
            serde_json::json!({
                "sections": [
                    { "feature": s0_id, "at": 0.0 },
                    { "feature": s1_id, "at": 10.0 }
                ]
            }),
            &mut session,
            &ui,
        )
        .expect("loft tapered slots");
    let loft_id = session.features().last().expect("loft").id.clone();
    let loft_body = session
        .features()
        .last()
        .and_then(|f| f.body.as_ref())
        .expect("loft body");
    let loft_top_seed = loft_body
        .edges
        .iter()
        .position(|e| {
            let p0 = loft_body.vertex(e.vertices[0]).map(|v| v.point.z);
            let p1 = loft_body.vertex(e.vertices[1]).map(|v| v.point.z);
            p0.is_some_and(|z| (z - 10.0).abs() < 1e-4)
                && p1.is_some_and(|z| (z - 10.0).abs() < 1e-4)
        })
        .expect("loft top rim edge");
    let loft_obs = registry
        .call(
            "observe.tangent_chain",
            serde_json::json!({
                "id": loft_id,
                "seed_edge": loft_top_seed,
                "angle_tolerance": 1e-4
            }),
            &mut session,
            &ui,
        )
        .expect("observe.tangent_chain loft");
    assert!(
        loft_obs.result["edges"]
            .as_array()
            .is_some_and(|a| a.len() >= 4),
        "loft top G1 rim must expand across full closed chain: {:?}",
        loft_obs.result
    );

    // Negative angle_tolerance must be rejected cleanly before mutating session
    let err = registry
        .call(
            "doc.fillet",
            serde_json::json!({
                "id": loft_id,
                "seed_edge": loft_top_seed,
                "tangent_chain": true,
                "angle_tolerance": -0.01,
                "radius": 0.4
            }),
            &mut session,
            &ui,
        )
        .expect_err("negative angle_tolerance must fail");
    assert!(
        err.to_string().contains("angle tolerance"),
        "unexpected error for negative angle_tolerance: {err}"
    );

    registry
        .call(
            "doc.fillet",
            serde_json::json!({
                "id": loft_id,
                "seed_edge": loft_top_seed,
                "tangent_chain": true,
                "angle_tolerance": 1e-4,
                "radius": 0.4
            }),
            &mut session,
            &ui,
        )
        .expect("fillet loft G1 tangent chain");
    let filleted_loft = session
        .features()
        .iter()
        .find(|f| f.id == loft_id)
        .and_then(|f| f.body.as_ref())
        .expect("filleted loft body");
    cadio_kernel::validate::validate(filleted_loft).expect("valid filleted loft");
    let loft_mesh = cadio_kernel::tessellate::tessellate(filleted_loft, filleted_loft.tolerance)
        .expect("loft mesh");
    assert!(
        cadio_kernel::tessellate::is_closed(&loft_mesh),
        "filleted loft tangent chain must tessellate watertightly"
    );

    let document = save(&session);
    let replayed = replay(&registry, &document).expect("replay tangent-chain fillets");
    assert_eq!(
        replayed
            .features()
            .iter()
            .find(|f| f.id == loft_id)
            .and_then(|f| f.body.as_ref())
            .map(|b| &b.shells),
        Some(&filleted_loft.shells),
        "replayed tangent-chain loft fillet should match original shells"
    );
}
