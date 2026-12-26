//! End-to-end Rust DSL -> Session replay -> `observe.draft_analysis` / `observe.routing_bom` ->
//! lossless `lift_document` round-trip tests for Wave 4B Mold & Castings and Piping / Wire Routing.

use cadio_app::session::{ParamCheck, Registry, UiSnapshot, builtin, program};
use cadio_design::{eval_rust_dsl, lift_document};
use cadio_kernel::mass;
use cadio_kernel::validate::validate;
use serde_json::json;

#[test]
fn dsl_mold_and_routing_verticals_replay_observe_and_lift_losslessly() {
    let mold_source = r#"
use cadio_design::{Mold, Part, ShrinkageSpec};

pub fn molded_enclosure() -> Part {
    Part::new("molded_enclosure")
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

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    // 1. Evaluate, replay, and observe Mold DSL.
    let mold_eval = eval_rust_dsl(mold_source).expect("eval mold DSL");
    let mut mold_session =
        program::replay(&registry, &mold_eval.document).expect("replay mold DSL");
    let core_body = mold_session
        .document_feature("molded_enclosure/mold_core")
        .and_then(|f| f.body.as_deref())
        .expect("replayed mold core");
    let cavity_body = mold_session
        .document_feature("molded_enclosure/mold_cavity")
        .and_then(|f| f.body.as_deref())
        .expect("replayed mold cavity");
    validate(core_body).expect("core solid valid");
    validate(cavity_body).expect("cavity solid valid");
    let core_vol = mass::volume(core_body);
    let cavity_vol = mass::volume(cavity_body);

    let draft_obs = registry
        .call(
            "observe.draft_analysis",
            json!({ "id": "molded_enclosure/scaled", "pull_direction": [0.0, 0.0, 1.0], "min_draft_angle_deg": 2.0 }),
            &mut mold_session,
            &ui,
        )
        .expect("observe.draft_analysis on DSL solid")
        .result;
    assert_eq!(draft_obs["undercut_count"], json!(0));

    let mold_lifted = lift_document(&mold_eval.document);
    assert!(
        mold_lifted.unlifted.is_empty(),
        "mold lift had unlifted records: {:?}\n{}",
        mold_lifted.unlifted,
        mold_lifted.source
    );
    let mold_re = eval_rust_dsl(&mold_lifted.source).expect("re-eval lifted mold source");
    let mold_re_session =
        program::replay(&registry, &mold_re.document).expect("re-replay lifted mold");
    assert_eq!(
        core_vol.to_bits(),
        mass::volume(
            mold_re_session
                .document_feature("molded_enclosure/mold_core")
                .and_then(|f| f.body.as_deref())
                .unwrap()
        )
        .to_bits()
    );
    assert_eq!(
        cavity_vol.to_bits(),
        mass::volume(
            mold_re_session
                .document_feature("molded_enclosure/mold_cavity")
                .and_then(|f| f.body.as_deref())
                .unwrap()
        )
        .to_bits()
    );

    // 2. Evaluate, replay, and observe Piping + Fittings + Wire Harness DSL.
    let routing_source = r#"
use cadio_design::{Part, PipeRoute, RoutingFitting, Sketch3D, WireHarness};

pub fn routed_subsystem() -> Part {
    let pipe_path = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([100.0, 0.0, 0.0])
        .point([100.0, 100.0, 0.0])
        .point([100.0, 100.0, 80.0])
        .line_3d(0, 1)
        .line_3d(1, 2)
        .line_3d(2, 3);

    let harness_path = Sketch3D::new()
        .point([0.0, -70.0, 0.0])
        .point([80.0, -70.0, 0.0])
        .point([80.0, -70.0, 80.0])
        .line_3d(0, 1)
        .line_3d(1, 2);

    Part::new("routed_subsystem")
        .sketch_3d("pipe_sk", pipe_path)
        .pipe_route(
            "main_pipe",
            "pipe_sk",
            PipeRoute::new(20.0, 2.0, 25.0).bend_radius(30.0).density(7.85),
        )
        .routing_fitting(
            "inlet_flange",
            RoutingFitting::flange(20.0, 70.0, 10.0, 4, 50.0, 8.0)
                .at([-10.0, 0.0, 0.0], [1.0, 0.0, 0.0], None),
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

    let routing_eval = eval_rust_dsl(routing_source).expect("eval routing DSL");
    let mut routing_session =
        program::replay(&registry, &routing_eval.document).expect("replay routing DSL");

    let bom = registry
        .call("observe.routing_bom", json!({}), &mut routing_session, &ui)
        .expect("observe.routing_bom on DSL session")
        .result;
    assert_eq!(bom["passed"], json!(true));
    assert_eq!(bom["pipes"].as_array().unwrap().len(), 1);
    assert_eq!(bom["fittings"].as_array().unwrap().len(), 1);
    let harnesses = bom["harnesses"].as_array().unwrap();
    assert_eq!(harnesses.len(), 1);
    assert_eq!(harnesses[0]["wires"].as_array().unwrap().len(), 4);

    let orig_pipe_vol = mass::volume(
        routing_session
            .document_feature("routed_subsystem/main_pipe")
            .and_then(|f| f.body.as_deref())
            .unwrap(),
    );
    let orig_harness_vol = mass::volume(
        routing_session
            .document_feature("routed_subsystem/bus_harness")
            .and_then(|f| f.body.as_deref())
            .unwrap(),
    );

    let routing_lifted = lift_document(&routing_eval.document);
    assert!(
        routing_lifted.unlifted.is_empty(),
        "routing lift had unlifted records: {:?}\n{}",
        routing_lifted.unlifted,
        routing_lifted.source
    );
    let routing_re = eval_rust_dsl(&routing_lifted.source).expect("re-eval lifted routing source");
    let routing_re_session =
        program::replay(&registry, &routing_re.document).expect("re-replay lifted routing");
    assert_eq!(
        orig_pipe_vol.to_bits(),
        mass::volume(
            routing_re_session
                .document_feature("routed_subsystem/main_pipe")
                .and_then(|f| f.body.as_deref())
                .unwrap()
        )
        .to_bits()
    );
    assert_eq!(
        orig_harness_vol.to_bits(),
        mass::volume(
            routing_re_session
                .document_feature("routed_subsystem/bus_harness")
                .and_then(|f| f.body.as_deref())
                .unwrap()
        )
        .to_bits()
    );
}

#[test]
fn mold_split_statement_id_refusal_matches_between_native_eval_and_replay() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);

    // 1. Referencing the split statement ID ("mold") instead of an explicit output half MUST fail
    //    consistently in BOTH native Part::body() evaluation AND .cadio session replay.
    let bad_source = r#"
use cadio_design::{Mold, Part, ShrinkageSpec};

pub fn design() -> Part {
    Part::new("mold_parity")
        .box_("base", 24.0, 20.0, 6.0, 6.0)
        .mold_split(
            "mold",
            "base",
            Mold::split([0.0, 0.0, 1.0], 1.0).padding(10.0, 10.0, 10.0),
        )
        .mold_shrinkage("scaled", "mold", ShrinkageSpec::isotropic(1.5))
}
"#;
    let bad_eval = eval_rust_dsl(bad_source).expect("parse and lower bad mold reference");
    assert!(
        bad_eval.parts[0].body().is_err(),
        "native Part::body() must refuse referencing mold_split statement id `mold`"
    );
    assert!(
        program::replay(&registry, &bad_eval.document).is_err(),
        "session replay must refuse referencing mold_split statement id `mold`"
    );

    // 2. Referencing explicit output IDs (`core_id` / `cavity_id`) MUST succeed with matching
    //    volumes in BOTH native Part::body() evaluation AND .cadio session replay.
    let good_source = r#"
use cadio_design::{Mold, Part, ShrinkageSpec};

pub fn design() -> Part {
    Part::new("mold_parity")
        .box_("base", 24.0, 20.0, 6.0, 6.0)
        .mold_split(
            "mold",
            "base",
            Mold::split([0.0, 0.0, 1.0], 1.0)
                .padding(10.0, 10.0, 10.0)
                .core_id("lower_die")
                .cavity_id("upper_die"),
        )
        .mold_shrinkage("scaled_upper", "upper_die", ShrinkageSpec::isotropic(1.5))
}
"#;
    let good_eval = eval_rust_dsl(good_source).expect("eval good mold output reference");
    let native_body = good_eval.parts[0]
        .body()
        .expect("native Part::body() with explicit cavity_id");
    let native_vol = mass::volume(&native_body);

    let replayed =
        program::replay(&registry, &good_eval.document).expect("replay good mold output reference");
    let replay_vol = mass::volume(
        replayed
            .document_feature("mold_parity/scaled_upper")
            .and_then(|f| f.body.as_deref())
            .expect("replayed scaled_upper body"),
    );
    assert!(
        (native_vol - replay_vol).abs() <= 1e-6 * native_vol.max(1.0),
        "native vs replay volume mismatch: native={native_vol}, replay={replay_vol}"
    );
}
