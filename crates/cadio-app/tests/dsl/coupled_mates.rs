//! Wave 3 Track 3B end-to-end DSL -> session replay -> `observe.assembly_constraints` ->
//! `lift_document` -> `eval_rust_dsl` round-trip tests.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_design::{eval_rust_dsl, lift_document};
use serde_json::json;

fn placements_by_id(session: &Session) -> BTreeMap<String, [f64; 6]> {
    session
        .computed_features()
        .iter()
        .filter(|f| !f.suppressed)
        .map(|f| {
            let p = f.placement.to_occurrence_placement();
            (f.id.clone(), [p.x, p.y, p.z, p.spin, p.tilt, p.roll])
        })
        .collect()
}

#[test]
fn dsl_coupled_mates_replay_observe_and_lossless_lift_round_trip() {
    let source = r#"
use cadio_design::prelude::*;

pub fn frame() -> Part { Part::new("frame").box_("body", 10.0, 10.0, 5.0, 5.0) }
pub fn pinion() -> Part { Part::new("pinion").box_("body", 10.0, 10.0, 5.0, 5.0) }
pub fn gear() -> Part { Part::new("gear").box_("body", 10.0, 10.0, 5.0, 5.0) }
pub fn rack() -> Part { Part::new("rack").box_("body", 10.0, 10.0, 5.0, 5.0) }
pub fn slider() -> Part { Part::new("slider").box_("body", 10.0, 10.0, 5.0, 5.0) }

pub fn coupled_rig() -> Result<Assembly, String> {
    let mut asm = Assembly::new("coupled_rig");
    asm = asm.place("frame", Placement::origin(), 1)?;
    asm = asm.ground("coupled_rig/frame#1");
    asm = asm.place("pinion", Placement::origin(), 1)?;
    asm = asm.place("gear", Placement::at(mm(40.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("rack", Placement::at(mm(0.0), mm(25.0), mm(0.0)), 1)?;
    asm = asm.place_flexible("slider", Placement::at(mm(55.0), mm(50.0), mm(0.0)), 1)?;

    asm = asm.mate(
        "rev_pinion",
        TopologyAnchor::new("coupled_rig/frame#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("coupled_rig/pinion#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        MateKind::Revolute { angle: 60.0 },
    )?;
    asm = asm.mate(
        "rev_gear",
        TopologyAnchor::new("coupled_rig/frame#1", [40.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("coupled_rig/gear#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        MateKind::FreeRevolute,
    )?;
    asm = asm.gear_mate(
        "gear_1_2",
        TopologyAnchor::new("coupled_rig/pinion#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("coupled_rig/gear#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        0.5,
        true,
    )?;
    asm = asm.mate(
        "slide_rack",
        TopologyAnchor::new("coupled_rig/frame#1", [0.0, 25.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("coupled_rig/rack#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        MateKind::FreeSlider,
    )?;
    asm = asm.rack_and_pinion_mate(
        "rack_drive",
        TopologyAnchor::new("coupled_rig/pinion#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("coupled_rig/rack#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        15.0,
        false,
    )?;
    asm = asm.mate(
        "slide_lim",
        TopologyAnchor::new("coupled_rig/frame#1", [0.0, 50.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("coupled_rig/slider#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        MateKind::FreeSlider,
    )?;
    asm = asm.limit_distance_mate(
        "stop_lim",
        TopologyAnchor::new("coupled_rig/frame#1", [0.0, 50.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("coupled_rig/slider#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        0.0,
        40.0,
    )?;
    Ok(asm)
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval coupled DSL");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = program::replay(&registry, &evaluated.document).expect("replay DSL doc");

    let live = placements_by_id(&session);
    assert!((live["coupled_rig/gear#1"][3] - (-30.0)).abs() <= 1e-8);
    assert!((live["coupled_rig/rack#1"][0] - (15.0 * PI / 3.0)).abs() <= 1e-8);
    assert!((live["coupled_rig/slider#1"][0] - 40.0).abs() <= 1e-8);

    let rev = session.revision();
    let diag = registry
        .call(
            "observe.assembly_constraints",
            json!({}),
            &mut session,
            &UiSnapshot::default(),
        )
        .expect("observe.assembly_constraints")
        .result;
    assert_eq!(session.revision(), rev);
    assert_eq!(diag["total_dof"], json!(0));
    assert_eq!(diag["conflicting_mate_ids"], json!([]));
    assert_eq!(
        diag["flexible_occurrences"],
        json!(["coupled_rig/slider#1"])
    );
    let stop = diag["active_limits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["mate_id"] == "stop_lim")
        .expect("stop_lim");
    assert_eq!(stop["state"], json!("active_upper"));

    // Lift -> re-evaluate -> replay -> assert exact parity within `1e-9`.
    let lifted = lift_document(&evaluated.document);
    assert!(
        lifted.is_complete(),
        "expected lossless lift, got: {:?}",
        lifted.unlifted
    );
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted source");
    let re_session = program::replay(&registry, &re_eval.document).expect("replay lifted doc");
    let re_poses = placements_by_id(&re_session);
    for (id, orig) in &live {
        if !id.starts_with("coupled_rig/") {
            continue;
        }
        let suffix = id.strip_prefix("coupled_rig/").unwrap();
        let lifted_suffix = suffix.replace('#', "/body#");
        let rt = re_poses
            .iter()
            .find_map(|(k, v)| {
                (k.ends_with(&format!("/{suffix}")) || k.ends_with(&format!("/{lifted_suffix}")))
                    .then_some(v)
            })
            .unwrap_or_else(|| panic!("missing replayed pose for `{suffix}` in {re_poses:?}"));
        for k in 0..6 {
            assert!(
                (orig[k] - rt[k]).abs() <= 1e-9,
                "round-trip drift on `{id}` axis {k}: orig={}, rt={}",
                orig[k],
                rt[k]
            );
        }
    }
    let lifted_flex = re_session.flexible_occurrences();
    assert_eq!(lifted_flex.len(), 1);
    assert!(
        lifted_flex[0].ends_with("/slider#1") || lifted_flex[0].ends_with("/slider/body#1"),
        "expected flexible slider after lift, got {lifted_flex:?}"
    );
}
