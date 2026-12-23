use super::*;
use cadio_model::{Plane, Point3, Profile, Vector3};

/// The grid answers what counting every triangle answers: one ray, one parity, one answer.
#[test]
fn the_grid_and_the_whole_mesh_agree_on_every_sample() {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 5.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let body = crate::extrude_on(
        &Profile::circle(10.0),
        plane,
        crate::Limit::offset(5.0),
        crate::Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let prepared = Prepared::of(&body, Tolerance::default()).expect("a prepared cylinder");
    assert!(
        prepared.triangles.len() > 50,
        "a mesh worth indexing: {} triangles",
        prepared.triangles.len()
    );
    let (mut inside_count, mut outside_count) = (0, 0);
    for i in 0..12 {
        for j in 0..12 {
            for k in 0..12 {
                let point = [
                    -11.0 + i as f64 * 2.0,
                    -11.0 + j as f64 * 2.0,
                    -1.0 + k as f64 * 1.1,
                ];
                let counted = prepared
                    .triangles
                    .iter()
                    .filter(|triangle| crosses(triangle, point))
                    .count()
                    % 2
                    == 1;
                assert_eq!(prepared.contains(point), counted, "at {point:?}");
                if counted {
                    inside_count += 1;
                } else {
                    outside_count += 1;
                }
            }
        }
    }
    // Both answers appear, so the agreement is not the agreement of a constant.
    assert!(
        inside_count > 0 && outside_count > 0,
        "{inside_count}/{outside_count}"
    );
}

#[test]
fn indexed_body_is_sync_and_selected_pairs_are_deterministic() {
    fn assert_sync<T: Sync>() {}
    assert_sync::<IndexedBody<'_>>();

    let tol = Tolerance::default();
    let make_box = |cx: f64| {
        let plane = Plane::new(
            Point3::new(cx, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        crate::extrude_on(
            &Profile::rectangle(10.0, 10.0),
            plane,
            crate::Limit::offset(5.0),
            crate::Limit::offset(5.0),
            tol,
        )
        .expect("box")
    };

    // 0 overlaps 1; 2 is disjoint; 3 overlaps 4.
    let bodies = [
        make_box(0.0),
        make_box(5.0),
        make_box(50.0),
        make_box(100.0),
        make_box(104.0),
    ];
    // Intentionally supply pairs in non-sorted order to verify output preserves input order.
    let pairs = vec![(3, 4), (0, 2), (0, 1), (1, 2), (2, 4), (0, 4)];
    let results: Vec<_> = exact_interference_selected_pairs(&bodies, pairs.clone(), tol).collect();
    assert_eq!(results.len(), pairs.len());
    let out_pairs: Vec<(usize, usize)> = results.iter().map(|&(i, j, _)| (i, j)).collect();
    assert_eq!(out_pairs, pairs);

    // Pair (3, 4): overlap 6 x 10 x 10 = 600
    let hit_34 = results[0]
        .2
        .as_ref()
        .expect("ok")
        .as_ref()
        .expect("overlap");
    assert!((hit_34.overlap_volume - 600.0).abs() < 1e-3);
    // Pair (0, 2): disjoint
    assert!(results[1].2.as_ref().expect("ok").is_none());
    // Pair (0, 1): overlap 5 x 10 x 10 = 500
    let hit_01 = results[2]
        .2
        .as_ref()
        .expect("ok")
        .as_ref()
        .expect("overlap");
    assert!((hit_01.overlap_volume - 500.0).abs() < 1e-3);
    // Remaining pairs: disjoint
    assert!(results[3].2.as_ref().expect("ok").is_none());
    assert!(results[4].2.as_ref().expect("ok").is_none());
    assert!(results[5].2.as_ref().expect("ok").is_none());
}

#[test]
fn broad_phase_all_pairs_matches_brute_force_on_multi_body_assembly() {
    let tol = Tolerance::default();
    let make_box = |cx: f64, cy: f64, cz: f64, w: f64| {
        let plane = Plane::new(
            Point3::new(cx, cy, cz),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        crate::extrude_on(
            &Profile::rectangle(w, w),
            plane,
            crate::Limit::offset(w * 0.5),
            crate::Limit::offset(w * 0.5),
            tol,
        )
        .expect("box")
    };
    let make_cyl = |cx: f64, cy: f64, cz: f64, r: f64, h: f64| {
        let plane = Plane::new(
            Point3::new(cx, cy, cz),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        crate::extrude_on(
            &Profile::circle(r),
            plane,
            crate::Limit::offset(h * 0.5),
            crate::Limit::offset(h * 0.5),
            tol,
        )
        .expect("cyl")
    };

    // Mix of overlapping, nested, flush-touching, near-clearance, and far-disjoint solids.
    let mut bodies = vec![
        make_box(0.0, 0.0, 0.0, 10.0),
        make_box(6.0, 0.0, 0.0, 10.0),  // overlaps 0
        make_box(10.0, 0.0, 0.0, 10.0), // touches 0, overlaps 1
        make_box(0.0, 0.0, 0.0, 4.0),   // nested inside 0
        make_cyl(30.0, 0.0, 0.0, 5.0, 10.0),
        make_cyl(34.0, 0.0, 0.0, 5.0, 10.0),  // overlaps 4
        make_cyl(40.05, 0.0, 0.0, 5.0, 10.0), // 0.05 clearance from 4
    ];
    for k in 0..18 {
        let offset = 80.0 + k as f64 * 25.0;
        bodies.push(make_box(offset, (k % 3) as f64 * 20.0, 0.0, 8.0));
    }

    let mut brute_hits = Vec::new();
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let hit = exact_interference(&bodies[i], &bodies[j], tol).expect("brute pair");
            if let Some(h) = hit {
                brute_hits.push((i, j, h.overlap_volume));
            }
        }
    }
    assert!(
        brute_hits.len() >= 4,
        "expected multiple overlapping pairs in test fixture, got {}",
        brute_hits.len()
    );

    let all_pairs_hits: Vec<(usize, usize, f64)> = exact_interference_all_pairs(&bodies, tol)
        .into_iter()
        .map(|(i, j, res)| (i, j, res.expect("all_pairs ok").overlap_volume))
        .collect();
    assert_eq!(all_pairs_hits.len(), brute_hits.len());
    for ((bi, bj, bv), (ai, aj, av)) in brute_hits.iter().zip(all_pairs_hits.iter()) {
        assert_eq!((bi, bj), (ai, aj));
        assert!((bv - av).abs() < 1e-6, "pair ({bi},{bj}): {bv} vs {av}");
    }

    let iter_hits: Vec<(usize, usize, f64)> = exact_interferences(&bodies, tol)
        .filter_map(|(i, j, res)| res.expect("iter ok").map(|h| (i, j, h.overlap_volume)))
        .collect();
    assert_eq!(iter_hits.len(), brute_hits.len());
    for ((bi, bj, bv), (ii, ij, iv)) in brute_hits.iter().zip(iter_hits.iter()) {
        assert_eq!((bi, bj), (ii, ij));
        assert!((bv - iv).abs() < 1e-6, "pair ({bi},{bj}): {bv} vs {iv}");
    }
}
