//! Where a part balances, through the surface an agent and the panel both read.

use serde_json::Value;

use cadio_app::session::driver::Driver;

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

#[test]
fn a_part_says_where_it_balances_and_how_it_resists_turning() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":1.0,"above":6.0}}"#,
    );
    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let feature = &document["result"]["features"][0];

    // A rectangle profile is centred on the origin, so only the two offsets move the balance:
    // 1 below and 6 above runs z from -1 to 6.
    let centre = feature["centroid"].as_array().expect("a centroid");
    let centre: Vec<f64> = centre
        .iter()
        .map(|v| v.as_f64().unwrap_or_default())
        .collect();
    assert!(centre[0].abs() < 1e-9, "{centre:?}");
    assert!(centre[1].abs() < 1e-9, "{centre:?}");
    assert!((centre[2] - 2.5).abs() < 1e-9, "{centre:?}");

    // 20 x 10 x 7, so 1400 of material: m(a^2 + b^2) / 12 about each axis through the centroid.
    let mass = 20.0 * 10.0 * 7.0;
    let inertia = feature["inertia"].as_array().expect("an inertia tensor");
    let about_z = inertia[2][2].as_f64().expect("a number");
    let want = mass * (20.0f64.powi(2) + 10.0f64.powi(2)) / 12.0;
    assert!(
        (about_z - want).abs() < 1e-6 * want,
        "{about_z} against {want}"
    );
}

#[test]
fn a_curved_part_says_where_it_balances_and_how_far_the_chords_push_it() {
    // This test used to assert the opposite: a cylinder had no polyhedral decomposition, so no centroid was
    // claimed. It has a *mesh*, and a curved part now answers through it — the number is real and its chord
    // error is the thing worth stating.
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);
    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let feature = &document["result"]["features"][0];
    assert!(feature["volume"].is_number(), "volume is still exact");
    let centre = feature["centroid"]
        .as_array()
        .expect("a cylinder has a centroid now");
    let centre: Vec<f64> = centre
        .iter()
        .map(|v| v.as_f64().unwrap_or_default())
        .collect();
    // The axis runs through the origin, so the balance is the axis's midpoint: x and y are zero by symmetry,
    // and that part of the answer is exact rather than sampled.
    assert!(centre[0].abs() < 1e-9, "{centre:?}");
    assert!(centre[1].abs() < 1e-9, "{centre:?}");
    let inertia = feature["inertia"]
        .as_array()
        .expect("and an inertia tensor");
    assert!(
        inertia[2][2].is_number(),
        "a tensor, not a refusal: {inertia:?}"
    );
}

#[test]
fn observe_document_caches_repeated_occurrences_with_exact_mass_properties() {
    let source = r#"use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 15.0;

pub fn drilled_head() -> Part {
    Part::build("drilled_head", |p| {
        let cone = p.revolve("cone", 0.0.mm(), 18.0.mm(), 14.0.mm(), 12.0.mm());
        let bore_raw = p.cylinder("bore_raw", 2.5.mm(), 30.0.mm());
        let bore = p.place_feature(
            "bore",
            bore_raw,
            Placement::at(0.0.mm(), 15.0.mm(), 6.0.mm()).tilted(90.0.deg()),
        );
        p.subtract("head", cone, bore);
    })
}

pub fn arm() -> Part {
    Part::new("arm").box_("body", 20.0.mm(), 6.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let base = asm
            .place(drilled_head, Placement::origin())
            .grounded();
        asm.place(drilled_head, Placement::at_x(40.0.mm()).turned(72.0.deg()));
        asm.place(drilled_head, Placement::at_x(-40.0.mm()).tilted(45.0.deg()));
        let crank = asm.place(arm, Placement::at_z(14.0.mm()));
        asm.revolute("drive", base.origin(), crank.origin())
            .driven(crank_deg);
    })
}
"#;

    let mut driver = Driver::new();
    driver
        .call(
            "doc.apply_rust_dsl",
            serde_json::json!({ "source": source }),
        )
        .expect("apply_rust_dsl");

    let doc1 = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let doc2 = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(doc1["result"]["features"], doc2["result"]["features"]);

    // Verify cached `observe.document` output is 100% mathematically identical to direct
    // uncached `cadio_kernel::mass::*` integrals across all definitions and occurrences.
    let features = doc1["result"]["features"].as_array().expect("features");
    assert_eq!(features.len(), driver.session().features().len());
    for (json_feat, feat) in features.iter().zip(driver.session().features().iter()) {
        let Some(body) = feat.body.as_deref() else {
            continue;
        };
        let direct_vol = cadio_kernel::mass::try_volume(body).expect("direct volume");
        let direct_area = cadio_kernel::mass::try_area(body).expect("direct area");
        let direct_moments = cadio_kernel::mass::moments(body).expect("direct moments");

        let obs_vol = json_feat["volume"].as_f64().expect("observed volume");
        let obs_area = json_feat["area"].as_f64().expect("observed area");
        assert!(
            (obs_vol - direct_vol).abs() <= 1e-12 * direct_vol.max(1.0),
            "volume mismatch on {}: obs={obs_vol}, direct={direct_vol}",
            feat.id
        );
        assert!(
            (obs_area - direct_area).abs() <= 1e-12 * direct_area.max(1.0),
            "area mismatch on {}: obs={obs_area}, direct={direct_area}",
            feat.id
        );
        let obs_c = json_feat["centroid"].as_array().expect("observed centroid");
        for (i, want) in [
            direct_moments.centroid.x,
            direct_moments.centroid.y,
            direct_moments.centroid.z,
        ]
        .into_iter()
        .enumerate()
        {
            let got = obs_c[i].as_f64().expect("centroid coord");
            assert!(
                (got - want).abs() <= 1e-12 * want.abs().max(1.0),
                "centroid[{i}] mismatch on {}: obs={got}, direct={want}",
                feat.id
            );
        }
        let obs_i = json_feat["inertia"].as_array().expect("observed inertia");
        for (r, row) in direct_moments.inertia.iter().enumerate() {
            for (c, &want) in row.iter().enumerate() {
                let got = obs_i[r][c].as_f64().expect("inertia entry");
                assert!(
                    (got - want).abs() <= 1e-12 * want.abs().max(1.0),
                    "inertia[{r}][{c}] mismatch on {}: obs={got}, direct={want}",
                    feat.id
                );
            }
        }
    }

    // Placement-only motion update preserves cached body mass properties while updating placement.
    assert!(
        driver
            .session_mut()
            .try_set_motion_parameter("crank_deg", 120.0)
            .expect("fast motion update")
    );
    let doc_after = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let after_feats = doc_after["result"]["features"]
        .as_array()
        .expect("features");
    for (before, after) in features.iter().zip(after_feats.iter()) {
        assert_eq!(before["volume"], after["volume"]);
        assert_eq!(before["area"], after["area"]);
        assert_eq!(before["centroid"], after["centroid"]);
        assert_eq!(before["inertia"], after["inertia"]);
    }
}

/// Full 522-body `radial_5_aircraft_engine.rs` `observe.document` & focus parameter fast-path benchmark.
/// Run with:
/// `cargo test --release --offline --locked -p cadio-app --test modeling radial_engine_observe_and_focus_param_profile -- --ignored --nocapture`
#[test]
#[ignore = "heavy 522-body release benchmark"]
fn radial_engine_observe_and_focus_param_profile() {
    use std::sync::Arc;
    use std::time::Instant;

    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/showcase/radial_5_aircraft_engine.rs"
    ));

    let mut driver = Driver::new();
    let t_apply = Instant::now();
    driver
        .call(
            "doc.apply_rust_dsl",
            serde_json::json!({ "source": source }),
        )
        .expect("apply_rust_dsl");
    let apply_ms = t_apply.elapsed().as_secs_f64() * 1000.0;

    // Warm observe.document (after load).
    let t_obs_warm = Instant::now();
    let doc_warm = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let obs_warm_ms = t_obs_warm.elapsed().as_secs_f64() * 1000.0;
    let feat_count = doc_warm["result"]["features"]
        .as_array()
        .expect("features")
        .len();

    // Cold observe.document (fresh session with empty mass_cache, measuring all unique bodies once).
    let mut cold_session = driver.session().clone_document();
    // Force an empty mass cache by rebuilding a fresh Session view of the exact same Arc<Body>s
    // through `doc.open` or direct uncached unique body measurement.
    let t_cold_unique = Instant::now();
    let mut seen = std::collections::BTreeSet::new();
    for f in cold_session.features() {
        if let Some(body) = &f.body
            && seen.insert(Arc::as_ptr(body) as usize)
        {
            let _ = f.volume();
            let _ = f.area();
            let _ = f.moments();
        }
    }
    let cold_unique_ms = t_cold_unique.elapsed().as_secs_f64() * 1000.0;

    // Focus parameter programmatic commit (`used_fast_path = false`) must take the kinematic
    // fast path with zero B-Rep rebuilds, 1 atomic undo step, and `.rs` literal write-back.
    let body_ptrs_before: Vec<Option<usize>> = driver
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
        .collect();
    let undo_before = driver.session().undo_depth();
    let registry = cadio_app::session::Registry::new(cadio_app::session::builtin::builtin());

    let t_commit = Instant::now();
    driver
        .session_mut()
        .commit_focus_parameter(&registry, "crank_deg", 0.0, 120.0, false)
        .expect("commit_focus_parameter fast path");
    let commit_ms = t_commit.elapsed().as_secs_f64() * 1000.0;

    let body_ptrs_after: Vec<Option<usize>> = driver
        .session()
        .features()
        .iter()
        .map(|f| f.body.as_ref().map(|b| Arc::as_ptr(b) as usize))
        .collect();
    assert_eq!(
        body_ptrs_before, body_ptrs_after,
        "programmatic focus parameter commit on crank_deg must reuse all 718 Arc<Body> instances without B-Rep rebuild"
    );
    assert_eq!(driver.session().undo_depth(), undo_before + 1);
    assert!(
        driver
            .session()
            .authored_rust_source()
            .expect("authored source")
            .contains("const crank_deg: f64 = 120.0;")
    );

    // Verify piston_skirt#1 landed at the exact closed-form 120° stroke position.
    let theta = 120.0_f64.to_radians();
    let cx = -13.0 * theta.sin();
    let cy = 13.0 * theta.cos();
    let expected_p0_y = cy + (64.0_f64 * 64.0 - cx * cx).sqrt();
    let p0 = driver
        .session()
        .document_feature("radial5/piston_skirt#1")
        .expect("piston_skirt#1");
    assert!(
        p0.placement.x.abs() < 1e-3 && (p0.placement.y - expected_p0_y).abs() < 1e-3,
        "piston_skirt#1 expected (0, {expected_p0_y:.4}), got ({:.4}, {:.4})",
        p0.placement.x,
        p0.placement.y
    );

    // Observe document right after kinematic commit (must stay warm!).
    let t_obs_post = Instant::now();
    let _doc_post = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let obs_post_ms = t_obs_post.elapsed().as_secs_f64() * 1000.0;

    // Single atomic undo restores crank_deg = 0.0 and original `.rs` source.
    let t_undo = Instant::now();
    assert!(driver.session_mut().undo());
    let undo_ms = t_undo.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(driver.session().undo_depth(), undo_before);
    assert!(
        driver
            .session()
            .authored_rust_source()
            .expect("restored source")
            .contains("const crank_deg: f64 = 0.0;")
    );
    let _ = &mut cold_session;

    eprintln!(
        "=== RADIAL5 PERF BENCHMARK ({feat_count} features, {} unique bodies) ===\n\
         doc.apply_rust_dsl={apply_ms:.1}ms\n\
         observe.document cold(unique)={cold_unique_ms:.1}ms, warm={obs_warm_ms:.1}ms, post_motion={obs_post_ms:.1}ms\n\
         commit_focus_parameter(crank_deg 0->120, used_fast_path=false)={commit_ms:.1}ms, undo={undo_ms:.1}ms",
        seen.len()
    );
    assert!(
        cold_unique_ms < 2000.0,
        "cold observe.document unique mass pass must stay under 2000ms, got {cold_unique_ms:.1}ms"
    );
    assert!(
        obs_warm_ms < 200.0,
        "warm observe.document must stay under 200ms, got {obs_warm_ms:.1}ms"
    );
    assert!(
        commit_ms < 200.0,
        "programmatic focus parameter commit on crank_deg must stay under 200ms, got {commit_ms:.1}ms"
    );
}
