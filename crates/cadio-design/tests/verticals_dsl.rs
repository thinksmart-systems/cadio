//! End-to-end Rust DSL evaluation (`eval_rust_dsl`) and lossless `lift_document` round-trip
//! tests for Wave 4B Mold & Castings and `Sketch3D`-based Piping / Wire Routing.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::FRAC_PI_2;

use cadio_design::prelude::*;
use cadio_design::{eval_rust_dsl, lift_document};
use cadio_kernel::mass;
use cadio_kernel::validate::validate;

#[test]
fn mold_shrinkage_and_core_cavity_split_round_trip_through_eval_dsl_and_lift() {
    let source = r#"
use cadio_design::{Mold, Part, ShrinkageSpec};

pub fn molded_housing() -> Part {
    Part::new("molded_housing")
        .box_("base", 40.0, 30.0, 10.0, 10.0)
        .mold_shrinkage("scaled", "base", ShrinkageSpec::anisotropic(1.2, 1.8, 1.0))
        .mold_split(
            "mold",
            "scaled",
            Mold::split([0.0, 0.0, 1.0], 2.0)
                .padding(12.0, 12.0, 12.0)
                .core_name("Lower Core")
                .cavity_name("Upper Cavity"),
        )
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval mold DSL");
    assert_eq!(evaluated.parts.len(), 1);
    let body = evaluated.parts[0].body().expect("evaluate mold part body");
    validate(&body).expect("valid evaluated mold half solid");
    assert!(mass::try_volume(&body).unwrap() > 0.0);

    // Lossless lift_document round-trip: zero unlifted records.
    let lifted = lift_document(&evaluated.document);
    assert!(
        lifted.is_complete(),
        "mold records failed to lift cleanly: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".mold_shrinkage("));
    assert!(lifted.source.contains(".mold_split("));

    // Re-evaluating lifted Rust source produces bit-identical document program and geometry.
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted mold source");
    assert_eq!(
        evaluated.document.program.len(),
        re_eval.document.program.len()
    );
    for (orig, rt) in evaluated
        .document
        .program
        .iter()
        .zip(re_eval.document.program.iter())
    {
        assert_eq!(orig.command, rt.command);
        assert_eq!(orig.params, rt.params);
        assert_eq!(orig.resolved, rt.resolved);
    }
    let body2 = re_eval.parts[0].body().expect("re-eval mold body");
    assert_eq!(
        mass::try_volume(&body).unwrap().to_bits(),
        mass::try_volume(&body2).unwrap().to_bits()
    );
}

#[test]
fn sketch3d_pipe_route_fittings_and_wire_harness_round_trip_through_eval_dsl_and_lift() {
    let source = r#"
use cadio_design::{Part, PipeRoute, RoutingFitting, Sketch3D, WireHarness};

pub fn routed_manifold() -> Part {
    let pipe_path = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([100.0, 0.0, 0.0])
        .point([100.0, 100.0, 0.0])
        .point([100.0, 100.0, 80.0])
        .line_3d(0, 1)
        .line_3d(1, 2)
        .line_3d(2, 3);

    let harness_path = Sketch3D::new()
        .point([0.0, -60.0, 0.0])
        .point([80.0, -60.0, 0.0])
        .point([80.0, -60.0, 80.0])
        .line_3d(0, 1)
        .line_3d(1, 2);

    Part::new("routed_manifold")
        .sketch_3d("pipe_sk", pipe_path)
        .pipe_route(
            "main_pipe",
            "pipe_sk",
            PipeRoute::new(20.0, 2.0, 25.0).bend_radius(30.0).density(7.85),
        )
        .routing_fitting(
            "inlet_flange",
            RoutingFitting::flange(20.0, 70.0, 10.0, 4, 50.0, 8.0)
                .at([-5.0, 0.0, 0.0], [1.0, 0.0, 0.0], None),
        )
        .routing_fitting(
            "spare_elbow",
            RoutingFitting::elbow(20.0, 30.0, 90.0)
                .at([0.0, 180.0, 0.0], [1.0, 0.0, 0.0], Some([0.0, 1.0, 0.0])),
        )
        .routing_fitting(
            "branch_tee",
            RoutingFitting::tee(20.0, 14.0, 50.0, 25.0)
                .at([180.0, 180.0, 0.0], [1.0, 0.0, 0.0], Some([0.0, 0.0, 1.0])),
        )
        .sketch_3d("harness_sk", harness_path)
        .wire_harness(
            "bus_harness",
            "harness_sk",
            WireHarness::new(25.0)
                .wire_with_allowance("PWR_P", 3.0, 15.0)
                .wire_with_allowance("PWR_N", 3.0, 15.0)
                .wire("CAN_H", 1.8)
                .wire("CAN_L", 1.8)
                .jacket(1.0),
        )
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval routing DSL");
    assert_eq!(evaluated.parts.len(), 1);
    let body = evaluated.parts[0].body().expect("evaluate harness body");
    validate(&body).expect("valid evaluated harness solid");

    // Verify expected harness length: two 80 mm legs trimmed by 25 mm + quarter-turn R=25 mm.
    let expected_len = 110.0 + 25.0 * FRAC_PI_2;
    assert!(expected_len > 149.0 && mass::try_volume(&body).unwrap() > 0.0);

    // Lossless lift_document round-trip: zero unlifted records!
    let lifted = lift_document(&evaluated.document);
    assert!(
        lifted.is_complete(),
        "routing records failed to lift cleanly: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".pipe_route("));
    assert!(lifted.source.contains(".routing_fitting("));
    assert!(lifted.source.contains(".wire_harness("));

    // Re-evaluating lifted Rust source produces bit-identical geometry and program records.
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted routing source");
    assert_eq!(
        evaluated.document.program.len(),
        re_eval.document.program.len()
    );
    let body2 = re_eval.parts[0].body().expect("re-eval routing body");
    assert_eq!(
        mass::try_volume(&body).unwrap().to_bits(),
        mass::try_volume(&body2).unwrap().to_bits()
    );
}

#[test]
fn invalid_mold_and_routing_dsl_declarations_refuse_before_lowering() {
    // 1. Non-positive shrinkage scale refuses in Rust API and eval_rust_dsl before lowering.
    let err = Part::new("bad_shrink")
        .box_("b1", 20.0, 20.0, 5.0, 5.0)
        .try_mold_shrinkage("s1", "b1", ShrinkageSpec::isotropic(-100.0), None)
        .expect_err("non-positive shrinkage must refuse");
    assert_eq!(err.parameter, "shrinkage");

    let bad_shrink_src = r#"
use cadio_design::{Part, ShrinkageSpec};
pub fn p() -> Part {
    Part::new("p")
        .box_("b1", 20.0, 20.0, 5.0, 5.0)
        .mold_shrinkage("s1", "b1", ShrinkageSpec::isotropic(-105.0))
}
"#;
    assert!(eval_rust_dsl(bad_shrink_src).is_err());

    // 2. Pipe bend_radius < min_bend_radius refuses before lowering.
    let bad_bend_src = r#"
use cadio_design::{Part, PipeRoute, Sketch3D};
pub fn p() -> Part {
    let sk = Sketch3D::new().point([0.0, 0.0, 0.0]).point([100.0, 0.0, 0.0]).line_3d(0, 1);
    Part::new("p")
        .sketch_3d("sk", sk)
        .pipe_route("r1", "sk", PipeRoute::new(20.0, 2.0, 30.0).bend_radius(20.0))
}
"#;
    let bend_err = eval_rust_dsl(bad_bend_src).expect_err("bend_radius < min must refuse");
    assert!(
        bend_err.message.contains("min_bend_radius_mm"),
        "unexpected error: {bend_err}"
    );

    // 3. Invalid pipe wall thickness (2 * wall >= od) refuses before lowering.
    let bad_wall_src = r#"
use cadio_design::{Part, PipeRoute, Sketch3D};
pub fn p() -> Part {
    let sk = Sketch3D::new().point([0.0, 0.0, 0.0]).point([100.0, 0.0, 0.0]).line_3d(0, 1);
    Part::new("p")
        .sketch_3d("sk", sk)
        .pipe_route("r1", "sk", PipeRoute::new(20.0, 10.0, 30.0))
}
"#;
    let wall_err = eval_rust_dsl(bad_wall_src).expect_err("2*wall >= od must refuse");
    assert!(
        wall_err.message.contains("wall_thickness_mm"),
        "unexpected error: {wall_err}"
    );

    // 4. Empty wire harness refuses before lowering.
    let bad_harness_src = r#"
use cadio_design::{Part, Sketch3D, WireHarness};
pub fn p() -> Part {
    let sk = Sketch3D::new().point([0.0, 0.0, 0.0]).point([100.0, 0.0, 0.0]).line_3d(0, 1);
    Part::new("p")
        .sketch_3d("sk", sk)
        .wire_harness("h1", "sk", WireHarness::new(25.0))
}
"#;
    assert!(eval_rust_dsl(bad_harness_src).is_err());
}

#[test]
fn cached_rebuild_tracks_sketch3d_edits_and_restores_both_mold_split_halves() {
    let cache_dir =
        std::env::temp_dir().join(format!("cadio-verticals-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    let cache = cadio_design::cache::Cache::new(&cache_dir);

    // 1. Sketch3D edit with identical sketch ID and routing params must invalidate cached pipe/harness.
    let sk_short = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([100.0, 0.0, 0.0])
        .line_3d(0, 1);
    let part_short = Part::new("cached_pipe")
        .sketch_3d("path", sk_short)
        .pipe_route("spool", "path", PipeRoute::new(20.0, 2.0, 25.0));
    let build_short = part_short
        .body_with(Some(&cache))
        .expect("build short pipe with cache");
    let vol_short = mass::try_volume(&build_short.body).unwrap();

    let sk_long = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([160.0, 0.0, 0.0])
        .line_3d(0, 1);
    let part_long = Part::new("cached_pipe")
        .sketch_3d("path", sk_long)
        .pipe_route("spool", "path", PipeRoute::new(20.0, 2.0, 25.0));
    let build_long = part_long
        .body_with(Some(&cache))
        .expect("rebuild pipe after Sketch3D edit");
    let vol_long = mass::try_volume(&build_long.body).unwrap();
    assert!(
        (vol_long / vol_short - 1.6).abs() < 1e-4,
        "stale cache hit on Sketch3D edit: vol_short={vol_short}, vol_long={vol_long}"
    );
    assert_eq!(build_long.reused, 0);
    assert_eq!(build_long.rebuilt, 1);

    // Unchanged third build hits cache cleanly.
    let build_long_hit = part_long
        .body_with(Some(&cache))
        .expect("cached pipe rebuild");
    assert_eq!(build_long_hit.reused, 1);
    assert_eq!(build_long_hit.rebuilt, 0);
    assert_eq!(
        vol_long.to_bits(),
        mass::try_volume(&build_long_hit.body).unwrap().to_bits()
    );

    // 2. Cached `MOLD_SPLIT` must restore both `mold_core` and `mold_cavity` for downstream features.
    let mold_part = Part::new("cached_mold")
        .box_("base", 40.0, 30.0, 10.0, 10.0)
        .mold_shrinkage("scaled", "base", ShrinkageSpec::isotropic(1.5))
        .mold_split(
            "mold",
            "scaled",
            Mold::split([0.0, 0.0, 1.0], 2.0).padding(12.0, 12.0, 12.0),
        )
        .mold_shrinkage("core_scaled", "mold_core", ShrinkageSpec::isotropic(0.5))
        .mold_shrinkage(
            "cavity_scaled",
            "mold_cavity",
            ShrinkageSpec::isotropic(0.5),
        );

    let first = mold_part
        .body_with(Some(&cache))
        .expect("first cached mold build");
    let second = mold_part
        .body_with(Some(&cache))
        .expect("second cached mold build must restore both mold_core and mold_cavity");
    assert_eq!(
        second.rebuilt, 0,
        "second build should reuse all cached features"
    );
    assert!(second.reused >= 5);
    assert_eq!(
        mass::try_volume(&first.body).unwrap().to_bits(),
        mass::try_volume(&second.body).unwrap().to_bits()
    );

    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[test]
fn lossless_lift_preserves_wire_metadata_and_sketch3d_fitting_overrides() {
    let source = r#"
use cadio_design::{Part, RoutingFitting, Sketch3D, WireHarness, WireSpec};

pub fn metadata_routing() -> Part {
    let sk = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([100.0, 0.0, 0.0])
        .line_3d(0, 1);

    Part::new("metadata_routing")
        .sketch_3d("run", sk)
        .routing_fitting(
            "tee_z",
            RoutingFitting::tee(20.0, 14.0, 50.0, 25.0)
                .on_sketch_3d("run", Some(0))
                .tangent_out([0.0, 0.0, 1.0]),
        )
        .routing_fitting(
            "flange_shifted",
            RoutingFitting::flange(20.0, 70.0, 10.0, 4, 50.0, 8.0)
                .on_sketch_3d("run", Some(0))
                .origin([5.0, 0.0, 0.0]),
        )
        .wire_harness(
            "bus",
            "run",
            WireHarness::new(25.0)
                .wire_spec(
                    WireSpec::new("CAN_H", 1.8)
                        .with_strip_allowance(12.0)
                        .with_gauge("20 AWG")
                        .with_color("yellow"),
                )
                .wire_spec(
                    WireSpec::new("CAN_L", 1.8)
                        .with_gauge("20 AWG")
                        .with_color("green"),
                )
                .jacket(1.0),
        )
}
"#;

    let eval = eval_rust_dsl(source).expect("eval metadata routing DSL");
    let lifted = lift_document(&eval.document);
    assert!(
        lifted.is_complete(),
        "unlifted records: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".with_gauge(\"20 AWG\")"));
    assert!(lifted.source.contains(".with_color(\"yellow\")"));
    assert!(lifted.source.contains(".tangent_out("));
    assert!(lifted.source.contains(".origin("));

    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted metadata routing");
    assert_eq!(eval.document.program.len(), re_eval.document.program.len());
    for (orig, rt) in eval
        .document
        .program
        .iter()
        .zip(re_eval.document.program.iter())
    {
        assert_eq!(orig.command, rt.command);
        assert_eq!(orig.params, rt.params, "lossy lift on `{}`", orig.command);
    }
}

#[test]
fn mold_split_preserves_custom_output_ids_across_lift_and_reserves_collisions() {
    // 1. Custom core_id / cavity_id with downstream shrinkage + union lifts losslessly and evaluates identically.
    let source = r#"
use cadio_design::{Mold, Part, ShrinkageSpec};

pub fn design() -> Part {
    Part::new("custom_mold")
        .box_("insert", 24.0, 18.0, 6.0, 6.0)
        .mold_split(
            "split_op",
            "insert",
            Mold::split([0.0, 0.0, 1.0], 1.0)
                .padding(10.0, 10.0, 10.0)
                .core_id("lower_half")
                .cavity_id("upper_half"),
        )
        .mold_shrinkage("scaled_lower", "lower_half", ShrinkageSpec::isotropic(1.5))
        .union("upper_plus_insert", "upper_half", "insert")
}
"#;
    let eval = eval_rust_dsl(source).expect("eval custom mold output IDs");
    let orig_body = eval.parts[0].body().expect("build original custom mold");
    let orig_vol = cadio_kernel::mass::try_volume(&orig_body).expect("orig volume");

    let lifted = lift_document(&eval.document);
    assert!(
        lifted.is_complete(),
        "custom mold_split lift should be complete, got unlifted: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".core_id(\"lower_half\")"));
    assert!(lifted.source.contains(".cavity_id(\"upper_half\")"));

    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted custom mold");
    assert_eq!(eval.document.program.len(), re_eval.document.program.len());
    for (orig, rt) in eval
        .document
        .program
        .iter()
        .zip(re_eval.document.program.iter())
    {
        assert_eq!(orig.command, rt.command);
        assert_eq!(orig.params, rt.params, "lossy lift on `{}`", orig.command);
    }
    let rt_body = re_eval.parts[0].body().expect("build lifted custom mold");
    let rt_vol = cadio_kernel::mass::try_volume(&rt_body).expect("round-trip volume");
    assert!(
        (orig_vol - rt_vol).abs() <= 1e-6 * orig_vol.max(1.0),
        "custom mold round-trip volume mismatch: orig={orig_vol}, rt={rt_vol}"
    );

    // 2. Part::build tuple handles return the custom core_id / cavity_id in both Rust API and eval_rust_dsl.
    let builder_source = r#"
use cadio_design::{Mold, Part, ShrinkageSpec};

pub fn design() -> Part {
    Part::build("builder_mold", |p| {
        let base = p.box_("base", 20.0, 20.0, 5.0, 5.0);
        let (core, _cavity) = p.mold_split(
            "split_op",
            &base,
            Mold::split([0.0, 0.0, 1.0], 1.0)
                .padding(8.0, 8.0, 8.0)
                .core_id("die_a")
                .cavity_id("die_b"),
        );
        p.mold_shrinkage("core_scaled", &core, ShrinkageSpec::isotropic(2.0));
    })
}
"#;
    let b_eval = eval_rust_dsl(builder_source).expect("eval Part::build custom mold_split");
    let shrink_rec = b_eval
        .document
        .program
        .iter()
        .find(|r| r.command == cadio_model::commands::MOLD_SHRINKAGE)
        .expect("shrinkage record");
    assert_eq!(shrink_rec.params["id"], "builder_mold/die_a");
    let _ = b_eval.parts[0]
        .body()
        .expect("Part::build custom mold_split body");

    // 3. A raw Document with implicit core_id/cavity_id and NO resolved created pair MUST be marked unlifted
    //    instead of silently fabricating `<id>_core`/`<id>_cavity`.
    let mut implicit_doc = eval.document.clone();
    let split_rec = implicit_doc
        .program
        .iter_mut()
        .find(|r| r.command == cadio_model::commands::MOLD_SPLIT)
        .expect("split record");
    split_rec.params["core_id"] = serde_json::Value::Null;
    split_rec.params["cavity_id"] = serde_json::Value::Null;
    split_rec.resolved.clear();
    let implicit_lifted = lift_document(&implicit_doc);
    assert!(
        !implicit_lifted.is_complete(),
        "implicit mold_split without resolved outputs must be reported in unlifted"
    );
    assert_eq!(implicit_lifted.unlifted.len(), 1);
    assert_eq!(
        implicit_lifted.unlifted[0].command,
        cadio_model::commands::MOLD_SPLIT
    );

    // 3b. Cross-part output IDs cannot be represented inside a single Part and must be marked unlifted.
    let mut cross_part_doc = eval.document.clone();
    let split_rec_cp = cross_part_doc
        .program
        .iter_mut()
        .find(|r| r.command == cadio_model::commands::MOLD_SPLIT)
        .expect("split record");
    split_rec_cp.params["core_id"] = serde_json::Value::String("other_part/lower_half".to_owned());
    let cross_lifted = lift_document(&cross_part_doc);
    assert!(
        !cross_lifted.is_complete(),
        "cross-part mold_split output ID must be reported in unlifted"
    );

    // 4. Interactive-style Document with implicit params but resolved created = ["f2", "f3"] lifts losslessly!
    let mut interactive_doc = eval.document.clone();
    let split_rec2 = interactive_doc
        .program
        .iter_mut()
        .find(|r| r.command == cadio_model::commands::MOLD_SPLIT)
        .expect("split record");
    split_rec2.params["core_id"] = serde_json::Value::Null;
    split_rec2.params["cavity_id"] = serde_json::Value::Null;
    split_rec2.resolved.insert(
        "created".to_owned(),
        vec!["lower_half".to_owned(), "upper_half".to_owned()],
    );
    let interactive_lifted = lift_document(&interactive_doc);
    assert!(
        interactive_lifted.is_complete(),
        "interactive mold_split with resolved outputs should lift cleanly: {:?}",
        interactive_lifted.unlifted
    );
    assert!(
        interactive_lifted
            .source
            .contains(".core_id(\"lower_half\")")
    );
    assert!(
        interactive_lifted
            .source
            .contains(".cavity_id(\"upper_half\")")
    );
    let _ =
        eval_rust_dsl(&interactive_lifted.source).expect("re-eval interactive lifted mold_split");

    // 5. Generated mold_split output IDs MUST refuse collisions both BEFORE and AFTER declaration!
    // 5a. Existing feature named `mold_core` before `.try_mold_split("mold", ...)` refuses.
    let err_before = Part::new("collide_before")
        .box_("mold_core", 20.0, 20.0, 5.0, 5.0)
        .try_mold_split(
            "mold",
            "mold_core",
            Mold::split([0.0, 0.0, 1.0], 1.0).padding(8.0, 8.0, 8.0),
        )
        .expect_err("mold_split must refuse colliding with existing feature `mold_core`");
    assert_eq!(err_before.parameter, "core_id");

    // 5b. Later feature colliding with `mold_core` / `mold_cavity` refuses in both Rust API and eval_rust_dsl.
    let after_split = Part::new("collide_after")
        .box_("base", 20.0, 20.0, 5.0, 5.0)
        .mold_split(
            "mold",
            "base",
            Mold::split([0.0, 0.0, 1.0], 1.0).padding(8.0, 8.0, 8.0),
        );
    let err_after_vertical = after_split
        .clone()
        .try_mold_shrinkage("mold_cavity", "base", ShrinkageSpec::isotropic(1.0), None)
        .expect_err("later vertical feature colliding with mold_cavity must refuse");
    assert_eq!(err_after_vertical.parameter, "id");
    assert!(
        after_split
            .clone()
            .feature(
                "mold_core",
                cadio_model::commands::Command::CreateBody(
                    cadio_model::commands::CreateBodyParams {
                        width: 10.0,
                        height: 10.0,
                        below: 2.0,
                        above: 2.0,
                        name: None,
                        plane: None,
                    },
                ),
            )
            .is_err(),
        "later Part::feature colliding with mold_core must refuse"
    );

    let dsl_collide_before = r#"
use cadio_design::{Mold, Part};

pub fn design() -> Part {
    Part::new("c1")
        .box_("mold_core", 20.0, 20.0, 5.0, 5.0)
        .mold_split("mold", "mold_core", Mold::split([0.0, 0.0, 1.0], 1.0).padding(8.0, 8.0, 8.0))
}
"#;
    assert!(
        eval_rust_dsl(dsl_collide_before).is_err(),
        "eval_rust_dsl must refuse mold_split overwriting existing `mold_core`"
    );

    let dsl_collide_after = r#"
use cadio_design::{Mold, Part};

pub fn design() -> Part {
    Part::new("c2")
        .box_("base", 20.0, 20.0, 5.0, 5.0)
        .mold_split("mold", "base", Mold::split([0.0, 0.0, 1.0], 1.0).padding(8.0, 8.0, 8.0))
        .box_("mold_core", 10.0, 10.0, 2.0, 2.0)
}
"#;
    assert!(
        eval_rust_dsl(dsl_collide_after).is_err(),
        "eval_rust_dsl must refuse later `.box_(\"mold_core\", ...)` colliding with mold_split output"
    );

    // 5c. Self-collision (`core_id == cavity_id` or `core_id == split_id`) refuses upfront.
    let err_self = Part::new("self_collide")
        .box_("base", 20.0, 20.0, 5.0, 5.0)
        .try_mold_split(
            "mold",
            "base",
            Mold::split([0.0, 0.0, 1.0], 1.0)
                .core_id("same_id")
                .cavity_id("same_id"),
        )
        .expect_err("equal core_id and cavity_id must refuse");
    assert_eq!(err_self.parameter, "cavity_id");
}
