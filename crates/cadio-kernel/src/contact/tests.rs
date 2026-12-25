use super::*;
use crate::capability::Limit;
use crate::extrude::extrude;
use cadio_model::{Body, Profile};

fn box_at(w: f64, d: f64, h: f64, tx: f64, ty: f64, tz: f64) -> Body {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(w, d),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        tol,
    )
    .expect("extrude box");
    body.translated([tx, ty, tz])
}

#[test]
fn a_missing_boundary_does_not_establish_contact() {
    let base = box_at(10., 10., 10., 0., 0., 0.);
    let mut empty = base.clone();
    empty.shells.clear();
    let graph = assembly_contact_graph(
        &[("a".to_owned(), &base), ("b".to_owned(), &empty)],
        Tolerance::default(),
        ContactTolerances::default(),
    );
    assert_eq!(graph.pairs[0].state, ContactState::Unverified);
    assert!(graph.pairs[0].gap_is_lower_bound);
}

#[test]
fn contact_graph_classifies_contact_near_gap_intersecting_and_disjoint() {
    let tol = Tolerance::default();
    let base = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
    let touching = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0);
    let near_gap = box_at(10.0, 10.0, 10.0, 0.0, 10.05, 0.0);
    let overlapping = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 9.0);
    let disjoint = box_at(10.0, 10.0, 10.0, 50.0, 0.0, 0.0);

    let graph = assembly_contact_graph(
        &[
            ("a_base".to_owned(), &base),
            ("b_touching".to_owned(), &touching),
            ("c_near".to_owned(), &near_gap),
            ("d_overlap".to_owned(), &overlapping),
            ("e_far".to_owned(), &disjoint),
        ],
        tol,
        ContactTolerances::default(),
    );

    let find = |x: &str, y: &str| {
        graph
            .pairs
            .iter()
            .find(|e| e.a == x && e.b == y)
            .expect("pair present")
    };

    let touch_edge = find("a_base", "b_touching");
    assert_eq!(touch_edge.state, ContactState::Contact);
    assert!(touch_edge.gap <= 1e-9);

    let near_edge = find("a_base", "c_near");
    assert_eq!(near_edge.state, ContactState::NearGap);
    assert!((near_edge.gap - 0.05).abs() < 1e-6);

    let overlap_edge = find("a_base", "d_overlap");
    assert_eq!(overlap_edge.state, ContactState::Intersecting);
    assert_eq!(overlap_edge.gap, 0.0);
    assert!((overlap_edge.overlap_volume.expect("vol") - 100.0).abs() < 1e-4);
    assert!((overlap_edge.overlap_depth.expect("depth") - 1.0).abs() < 1e-6);

    let far_edge = find("a_base", "e_far");
    assert_eq!(far_edge.state, ContactState::Disjoint);
    assert!((far_edge.gap - 40.0).abs() < 1e-6);
    assert!(far_edge.gap_is_lower_bound);
    assert!(!touch_edge.gap_is_lower_bound);
    assert!(!near_edge.gap_is_lower_bound);
    assert!(!overlap_edge.gap_is_lower_bound);
}

#[test]
fn bvh_parallel_contact_graph_matches_brute_force_and_filtered_preserves_required() {
    let tol = Tolerance::default();
    let contact_tols = ContactTolerances::default();
    let b0 = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
    let b1 = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0); // contact with b0
    let b2 = box_at(10.0, 10.0, 10.0, 0.0, 10.05, 0.0); // near_gap with b0
    let b3 = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 8.0); // intersecting b0
    let mut far = Vec::new();
    for k in 0..12 {
        far.push(box_at(6.0, 6.0, 6.0, 60.0 + k as f64 * 20.0, 0.0, 0.0));
    }

    let mut bodies: Vec<(String, &Body)> = vec![
        ("p00_base".to_owned(), &b0),
        ("p01_touch".to_owned(), &b1),
        ("p02_near".to_owned(), &b2),
        ("p03_overlap".to_owned(), &b3),
    ];
    for (k, b) in far.iter().enumerate() {
        bodies.push((format!("p{:02}_far", k + 4), b));
    }

    let full = assembly_contact_graph(&bodies, tol, contact_tols);
    assert_eq!(full.pairs.len(), bodies.len() * (bodies.len() - 1) / 2);

    // Verify every edge against independent brute-force bodies_gap + exact_interference.
    for edge in &full.pairs {
        let body_a = bodies.iter().find(|(n, _)| n == &edge.a).unwrap().1;
        let body_b = bodies.iter().find(|(n, _)| n == &edge.b).unwrap().1;
        let gap = crate::gap::bodies_gap(body_a, body_b, tol).expect("gap");
        let expected_state = if gap.distance <= contact_tols.contact_tol {
            match crate::interference::exact_interference(body_a, body_b, tol).expect("int") {
                Some(hit) if hit.overlap_volume > contact_tols.overlap_tol => {
                    ContactState::Intersecting
                }
                _ => ContactState::Contact,
            }
        } else if gap.distance <= contact_tols.near_tol {
            ContactState::NearGap
        } else {
            ContactState::Disjoint
        };
        assert_eq!(
            edge.state, expected_state,
            "pair ({}, {}) mismatch: got {:?}, expected {:?} (gap={})",
            edge.a, edge.b, edge.state, expected_state, gap.distance
        );
    }

    // Filtered graph omits unrequested disjoint pairs while keeping all non-disjoint edges
    // and any explicitly required disjoint pair (e.g., a declared `doc.fit`).
    let required = vec![(0usize, 10usize)];
    let filtered = assembly_contact_graph_filtered(&bodies, &required, false, tol, contact_tols);
    let non_disjoint_count = full
        .pairs
        .iter()
        .filter(|e| e.state != ContactState::Disjoint)
        .count();
    assert_eq!(filtered.pairs.len(), non_disjoint_count + 1);
    assert!(
        filtered
            .pairs
            .iter()
            .any(|e| e.a == "p00_base" && e.b == "p10_far" && e.state == ContactState::Disjoint)
    );
}

#[test]
fn connectivity_groups_touching_overlapping_mated_and_floating_bodies() {
    let tol = Tolerance::default();
    let base = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
    let touching = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0);
    let overlapping = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 9.0);
    let mated_clearance = box_at(10.0, 10.0, 10.0, 0.0, 10.1, 0.0);
    let floating = box_at(10.0, 10.0, 10.0, 80.0, 0.0, 0.0);

    let bodies: Vec<(String, &Body)> = vec![
        ("a_base".to_owned(), &base),
        ("b_touching".to_owned(), &touching),
        ("c_overlap".to_owned(), &overlapping),
        ("d_mated".to_owned(), &mated_clearance),
        ("e_floating".to_owned(), &floating),
    ];
    let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
    let graph = assembly_contact_graph(&bodies, tol, ContactTolerances::default());

    // Without extra edges: {a, b, c} touch/overlap; d_mated and e_floating are separate.
    let bare = assembly_connectivity(&body_ids, &graph, &[], None);
    assert_eq!(bare.body_count, 5);
    assert_eq!(bare.component_count, 3);
    assert_eq!(bare.touching_body_count, 3);
    assert_eq!(
        bare.floating_bodies,
        vec!["d_mated".to_owned(), "e_floating".to_owned()]
    );
    assert_eq!(
        bare.components,
        vec![
            vec![
                "a_base".to_owned(),
                "b_touching".to_owned(),
                "c_overlap".to_owned()
            ],
            vec!["d_mated".to_owned()],
            vec!["e_floating".to_owned()],
        ]
    );

    // With a declared fit/mate edge linking a_base <-> d_mated, only e_floating remains detached.
    let extra = vec![("a_base".to_owned(), "d_mated".to_owned())];
    let with_mate = assembly_connectivity(&body_ids, &graph, &extra, None);
    assert_eq!(with_mate.component_count, 2);
    assert_eq!(with_mate.touching_body_count, 3);
    assert_eq!(with_mate.floating_bodies, vec!["e_floating".to_owned()]);

    // Fast BVH connectivity matches graph-based connectivity exactly.
    let fast = assembly_connectivity_fast(&bodies, &extra, tol, 1e-3);
    assert_eq!(fast, with_mate);

    // With connectivity_tol = 0.2, d_mated (0.1 gap) counts as geometrically touching.
    let loose = assembly_connectivity(&body_ids, &graph, &[], Some(0.2));
    assert_eq!(loose.component_count, 2);
    assert_eq!(loose.touching_body_count, 4);
    assert_eq!(loose.floating_bodies, vec!["e_floating".to_owned()]);
}

#[test]
fn mated_pair_with_air_gap_is_not_bridged_and_is_reported() {
    let tol = Tolerance::default();
    // base <-> collar physically touch; gapped_rod has a 0.4 mm air gap from base
    // (like link_rod_shank -> knuckle_bushing) despite being kinematically mated.
    // bridge_a <-> bridge_b touch each other, and bridge_c touches bridge_b while
    // having a 0.4 mm air gap to bridge_a with a kinematic mate (indirectly connected).
    let base = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
    let collar = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0);
    let gapped_rod = box_at(10.0, 10.0, 10.0, 0.0, 10.4, 0.0);
    let fit_cap = box_at(10.0, 10.0, 10.0, 0.0, -10.1, 0.0);
    let bridge_top = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 10.0);
    let bridge_gapped = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 20.0);

    let bodies: Vec<(String, &Body)> = vec![
        ("a_base".to_owned(), &base),
        ("b_collar".to_owned(), &collar),
        ("c_gapped_rod".to_owned(), &gapped_rod),
        ("d_fit_cap".to_owned(), &fit_cap),
        ("e_bridge_top".to_owned(), &bridge_top),
        ("f_bridge_gapped".to_owned(), &bridge_gapped),
    ];
    let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
    let fit_edges = vec![("a_base".to_owned(), "d_fit_cap".to_owned())];
    let mate_edges = vec![
        // Physically touching mate -> valid, not flagged.
        ("a_base".to_owned(), "b_collar".to_owned()),
        // Fit-backed mate -> valid, not flagged.
        ("a_base".to_owned(), "d_fit_cap".to_owned()),
        // Gapped mate (0.4 mm air gap, otherwise disconnected) -> NOT bridged AND flagged.
        ("a_base".to_owned(), "c_gapped_rod".to_owned()),
        // Gapped mate (indirectly connected via b_collar -> e_bridge_top) -> STILL flagged.
        ("b_collar".to_owned(), "f_bridge_gapped".to_owned()),
    ];

    let graph = assembly_contact_graph(&bodies, tol, ContactTolerances::default());
    let from_graph =
        assembly_connectivity_with_mates(&body_ids, &graph, &fit_edges, &mate_edges, None);
    let fast = assembly_connectivity_fast_with_mates(&bodies, &fit_edges, &mate_edges, tol, 1e-3);

    assert_eq!(fast, from_graph);
    // c_gapped_rod cannot hide behind its kinematic mate: it remains floating (2 components).
    assert_eq!(fast.component_count, 2);
    assert_eq!(fast.floating_bodies, vec!["c_gapped_rod".to_owned()]);
    assert_eq!(
        fast.mated_with_air_gap,
        vec![
            ["a_base".to_owned(), "c_gapped_rod".to_owned()],
            ["b_collar".to_owned(), "f_bridge_gapped".to_owned()],
        ]
    );
}

#[test]
fn large_multibody_connectivity_fast_is_rapid_and_deterministic() {
    let tol = Tolerance::default();
    // 100 touching blocks in a 10x10 grid + 1 floating block + 1 gapped mated block.
    let mut owned: Vec<(String, Body)> = Vec::with_capacity(102);
    for row in 0..10 {
        for col in 0..10 {
            let id = format!("grid_{row:02}_{col:02}");
            owned.push((
                id,
                box_at(10.0, 10.0, 5.0, col as f64 * 10.0, row as f64 * 10.0, 0.0),
            ));
        }
    }
    owned.push((
        "floating_arc_proxy".to_owned(),
        box_at(6.0, 6.0, 5.0, 250.0, 0.0, 0.0),
    ));
    owned.push((
        "mated_gapped_part".to_owned(),
        box_at(10.0, 10.0, 5.0, 0.0, -10.4, 0.0),
    ));

    let refs: Vec<(String, &Body)> = owned.iter().map(|(id, b)| (id.clone(), b)).collect();
    let mates = vec![
        ("grid_00_00".to_owned(), "grid_00_01".to_owned()),
        ("grid_00_00".to_owned(), "mated_gapped_part".to_owned()),
    ];

    #[cfg(not(target_arch = "wasm32"))]
    let t0 = std::time::Instant::now();
    let first = assembly_connectivity_fast_with_mates(&refs, &[], &mates, tol, 1e-3);
    #[cfg(not(target_arch = "wasm32"))]
    let elapsed = t0.elapsed();
    let second = assembly_connectivity_fast_with_mates(&refs, &[], &mates, tol, 1e-3);

    assert_eq!(first, second, "connectivity summary must be deterministic");
    assert_eq!(first.body_count, 102);
    assert_eq!(first.component_count, 3);
    assert_eq!(first.touching_body_count, 100);
    assert_eq!(
        first.floating_bodies,
        vec![
            "floating_arc_proxy".to_owned(),
            "mated_gapped_part".to_owned(),
        ]
    );
    assert_eq!(
        first.mated_with_air_gap,
        vec![["grid_00_00".to_owned(), "mated_gapped_part".to_owned()]]
    );
    #[cfg(not(target_arch = "wasm32"))]
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "102-body connectivity took too long: {elapsed:?}"
    );
}

#[test]
fn unverified_mated_pair_is_reported_as_unverified_not_air_gap() {
    let tol = Tolerance::default();
    let solid = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
    let mut empty = solid.clone();
    empty.shells.clear();
    let bodies: Vec<(String, &Body)> = vec![
        ("a_solid".to_owned(), &solid),
        ("b_empty".to_owned(), &empty),
    ];
    let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
    let mates = vec![("a_solid".to_owned(), "b_empty".to_owned())];

    // Graph path: an Unverified ContactEdge (even with gap == 0.0) must not emit an air gap.
    let unverified_graph = ContactGraph {
        body_count: 2,
        pairs: vec![ContactEdge {
            a: "a_solid".to_owned(),
            b: "b_empty".to_owned(),
            state: ContactState::Unverified,
            gap: 0.0,
            gap_is_lower_bound: false,
            overlap_volume: None,
            overlap_depth: None,
            overlap_approximate: false,
            overlap_resolution: None,
        }],
    };
    let from_graph =
        assembly_connectivity_with_mates(&body_ids, &unverified_graph, &[], &mates, None);
    assert!(from_graph.mated_with_air_gap.is_empty());
    assert_eq!(
        from_graph.mated_unverified,
        vec![["a_solid".to_owned(), "b_empty".to_owned()]]
    );

    // Fast path: missing bounds / degenerate body must report mated_unverified, not air gap.
    let fast = assembly_connectivity_fast_with_mates(&bodies, &[], &mates, tol, 1e-3);
    assert!(fast.mated_with_air_gap.is_empty());
    assert_eq!(
        fast.mated_unverified,
        vec![["a_solid".to_owned(), "b_empty".to_owned()]]
    );
}

#[test]
fn multishell_contained_component_is_detected_by_fast_connectivity() {
    let tol = Tolerance::default();
    // Multi-shell body: one shell at [0, 10]^3 and a second shell far away at [100, 110]^3.
    let first_shell = box_at(10.0, 10.0, 10.0, 5.0, 5.0, 5.0);
    let far_shell = box_at(10.0, 10.0, 10.0, 105.0, 105.0, 105.0);
    let multi_body = crate::fuse::general_fuse(
        &first_shell,
        &far_shell,
        crate::BooleanOperation::Union,
        tol,
    )
    .expect("disjoint union")
    .body;
    // Enclosing box spans [-5, 15]^3: encloses the first shell completely with no overlapping
    // face AABBs, while neither overall AABB contains the other.
    let enclosing = box_at(20.0, 20.0, 20.0, 5.0, 5.0, 5.0);
    let bodies: Vec<(String, &Body)> = vec![
        ("a_multi".to_owned(), &multi_body),
        ("b_enclosing".to_owned(), &enclosing),
    ];
    let mates = vec![("a_multi".to_owned(), "b_enclosing".to_owned())];
    let fast = assembly_connectivity_fast_with_mates(&bodies, &[], &mates, tol, 1e-3);
    assert_eq!(fast.component_count, 1);
    assert_eq!(fast.touching_body_count, 2);
    assert!(fast.mated_with_air_gap.is_empty());
    assert!(fast.mated_unverified.is_empty());
}
