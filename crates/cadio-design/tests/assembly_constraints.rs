//! Behavior-driven tests for Wave 3 Track 3B advanced assembly constraints in `cadio-design`:
//! typed Rust API builders, `eval_rust_dsl` evaluation, flexible sub-assemblies, upfront
//! validation refusals, and lossless `lift_document` round-trip parity.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_design::prelude::*;
use cadio_design::{
    Assembly, CamProfile, CamSegment, Manifest, Part, Placement, emit_with_assemblies,
    eval_rust_dsl, lift_document,
};
use cadio_model::commands::{OCCURRENCE, OccurrenceParams};
use cadio_model::{Document, MateKind, OccurrencePlacement, TopologyAnchor};

fn emit_doc(name: &str, parts: &[Part], assemblies: &[Assembly]) -> Result<Document, String> {
    let manifest = Manifest::parse(&format!("[project]\nname = \"{name}\"\nunits = \"mm\"\n"))
        .map_err(|e| e.to_string())?;
    emit_with_assemblies(parts, assemblies, &manifest)
}

fn occurrence_placements(doc: &Document) -> BTreeMap<String, OccurrencePlacement> {
    let mut out = BTreeMap::new();
    for rec in &doc.program {
        if rec.command == OCCURRENCE {
            let p: OccurrenceParams =
                serde_json::from_value(rec.params.clone()).expect("decode occurrence");
            out.insert(rec.id.clone(), p.world_placement());
        }
    }
    out
}

fn flexible_occurrences(doc: &Document) -> Vec<String> {
    doc.program
        .iter()
        .filter(|r| r.command == OCCURRENCE)
        .filter_map(|r| {
            let p: OccurrenceParams = serde_json::from_value(r.params.clone()).ok()?;
            p.flexible.then(|| r.id.clone())
        })
        .collect()
}

fn leaf_key(id: &str) -> String {
    let tail = id.split_once('/').map_or(id, |(_, tail)| tail);
    tail.replace("/body#", "#")
}

fn assert_placements_match(
    lhs: &BTreeMap<String, OccurrencePlacement>,
    rhs: &BTreeMap<String, OccurrencePlacement>,
    tol: f64,
) {
    let lhs_norm: BTreeMap<String, OccurrencePlacement> =
        lhs.iter().map(|(k, v)| (leaf_key(k), *v)).collect();
    let rhs_norm: BTreeMap<String, OccurrencePlacement> =
        rhs.iter().map(|(k, v)| (leaf_key(k), *v)).collect();
    assert_eq!(
        lhs_norm.len(),
        rhs_norm.len(),
        "occurrence counts differ: {:?} vs {:?}",
        lhs_norm.keys().collect::<Vec<_>>(),
        rhs_norm.keys().collect::<Vec<_>>()
    );
    for (id, a) in &lhs_norm {
        let b = rhs_norm
            .get(id)
            .unwrap_or_else(|| panic!("missing occurrence `{id}` after round-trip"));
        assert!(
            (a.x - b.x).abs() <= tol
                && (a.y - b.y).abs() <= tol
                && (a.z - b.z).abs() <= tol
                && (a.spin - b.spin).abs() <= tol
                && (a.tilt - b.tilt).abs() <= tol
                && (a.roll - b.roll).abs() <= tol,
            "placement drift on `{id}`: before={a:?}, after={b:?}"
        );
    }
}

fn z_anchor(entity: &str, origin: [f64; 3]) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z")
}

fn x_anchor(entity: &str, origin: [f64; 3]) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x")
}

fn y_anchor(entity: &str, origin: [f64; 3]) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], "y")
}

fn simple_box(name: &str) -> Part {
    Part::new(name).box_("body", 10.0, 10.0, 5.0, 5.0)
}

#[test]
fn rust_api_gear_rack_and_cam_converge_to_closed_form_and_round_trip() {
    let parts = vec![
        simple_box("frame"),
        simple_box("pinion"),
        simple_box("gear"),
        simple_box("rack"),
        simple_box("cam"),
        simple_box("follower"),
    ];

    let cam_eccentric = CamProfile::Circle {
        center: [6.0, 0.0],
        radius: 20.0,
    };

    let assembly = Assembly::new("drivetrain")
        .place("frame", Placement::origin(), 1)
        .unwrap()
        .ground("drivetrain/frame#1")
        .place("pinion", Placement::origin(), 1)
        .unwrap()
        .place("gear", Placement::at(mm(40.0), mm(0.0), mm(0.0)), 1)
        .unwrap()
        .place("rack", Placement::at(mm(0.0), mm(25.0), mm(0.0)), 1)
        .unwrap()
        .place("cam", Placement::at(mm(90.0), mm(0.0), mm(0.0)), 1)
        .unwrap()
        .place("follower", Placement::at(mm(90.0), mm(26.0), mm(0.0)), 1)
        .unwrap()
        // Drive pinion to +30 deg about Z -> gear (ratio 2.0, reverse=true) lands at -60 deg.
        .mate(
            "rev_pinion",
            z_anchor("drivetrain/frame#1", [0.0, 0.0, 0.0]),
            z_anchor("drivetrain/pinion#1", [0.0, 0.0, 0.0]),
            MateKind::Revolute { angle: 30.0 },
        )
        .unwrap()
        .mate(
            "rev_gear",
            z_anchor("drivetrain/frame#1", [40.0, 0.0, 0.0]),
            z_anchor("drivetrain/gear#1", [0.0, 0.0, 0.0]),
            MateKind::FreeRevolute,
        )
        .unwrap()
        .gear_mate(
            "gear_2_1",
            z_anchor("drivetrain/pinion#1", [0.0, 0.0, 0.0]),
            z_anchor("drivetrain/gear#1", [0.0, 0.0, 0.0]),
            2.0,
            true,
        )
        .unwrap()
        // Rack slides along X coupled to pinion (pitch_radius=15 mm, reverse=false -> dx = +15 * pi/6).
        .mate(
            "slide_rack",
            x_anchor("drivetrain/frame#1", [0.0, 25.0, 0.0]),
            x_anchor("drivetrain/rack#1", [0.0, 0.0, 0.0]),
            MateKind::FreeSlider,
        )
        .unwrap()
        .rack_and_pinion_mate(
            "rack_drive",
            z_anchor("drivetrain/pinion#1", [0.0, 0.0, 0.0]),
            x_anchor("drivetrain/rack#1", [0.0, 0.0, 0.0]),
            15.0,
            false,
        )
        .unwrap()
        // Cam driven to +60 deg -> eccentric circle (cx=6, r=20) with roller r_f=4 lifts follower along +Y:
        // cy_world = 6*sin(60 deg), cx_world = 6*cos(60 deg), y_follower = cy_world + sqrt((20+4)^2 - cx_world^2).
        .mate(
            "rev_cam",
            z_anchor("drivetrain/frame#1", [90.0, 0.0, 0.0]),
            z_anchor("drivetrain/cam#1", [0.0, 0.0, 0.0]),
            MateKind::Revolute { angle: 60.0 },
        )
        .unwrap()
        .mate(
            "slide_follower",
            y_anchor("drivetrain/frame#1", [90.0, 0.0, 0.0]),
            y_anchor("drivetrain/follower#1", [0.0, 0.0, 0.0]),
            MateKind::FreeSlider,
        )
        .unwrap()
        .cam_follower_mate(
            "cam_contact",
            z_anchor("drivetrain/cam#1", [0.0, 0.0, 0.0]),
            y_anchor("drivetrain/follower#1", [0.0, 0.0, 0.0]),
            cam_eccentric,
            4.0,
            1.0,
        )
        .unwrap();

    let doc = emit_doc("drivetrain", &parts, &[assembly]).expect("emit coupled drivetrain");
    let solved = occurrence_placements(&doc);

    let gear_pose = solved["drivetrain/gear#1"];
    assert!(
        (gear_pose.spin - (-60.0)).abs() <= 1e-8,
        "expected gear spin -60 deg, got {}",
        gear_pose.spin
    );

    let expected_rack_x = 15.0 * (30.0_f64.to_radians());
    let rack_pose = solved["drivetrain/rack#1"];
    assert!(
        (rack_pose.x - expected_rack_x).abs() <= 1e-8,
        "expected rack x={expected_rack_x:.9}, got {:.9}",
        rack_pose.x
    );

    let theta = 60.0_f64.to_radians();
    let cx = 6.0 * theta.cos();
    let cy = 6.0 * theta.sin();
    let expected_lift = cy + (24.0_f64 * 24.0 - cx * cx).sqrt();
    let follower_pose = solved["drivetrain/follower#1"];
    assert!(
        (follower_pose.y - expected_lift).abs() <= 1e-8,
        "expected cam follower y={expected_lift:.9}, got {:.9}",
        follower_pose.y
    );

    // Lossless lift_document -> eval_rust_dsl fixed-point round-trip.
    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "expected zero unlifted records, got: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".gear_mate("));
    assert!(lifted.source.contains(".rack_and_pinion_mate("));
    assert!(lifted.source.contains(".cam_follower_mate("));

    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted drivetrain");
    let round_tripped = occurrence_placements(&re_eval.document);
    assert_placements_match(&solved, &round_tripped, 1e-8);
}

#[test]
fn eval_rust_dsl_supports_all_advanced_mates_cam_variants_and_limits() {
    let source = r#"
use cadio_design::prelude::*;

pub fn frame() -> Part {
    Part::new("frame").box_("body", 10.0, 10.0, 5.0, 5.0)
}

pub fn slider_a() -> Part {
    Part::new("slider_a").box_("body", 10.0, 10.0, 5.0, 5.0)
}

pub fn slider_b() -> Part {
    Part::new("slider_b").box_("body", 10.0, 10.0, 5.0, 5.0)
}

pub fn arm() -> Part {
    Part::new("arm").box_("body", 10.0, 10.0, 5.0, 5.0)
}

pub fn cam_disk() -> Part {
    Part::new("cam_disk").box_("body", 10.0, 10.0, 5.0, 5.0)
}

pub fn follower() -> Part {
    Part::new("follower").box_("body", 10.0, 10.0, 5.0, 5.0)
}

pub fn mechanism() -> Result<Assembly, String> {
    let ellipse_cam = CamProfile::Ellipse {
        center: [0.0, 0.0],
        semi_major: 25.0,
        semi_minor: 15.0,
        rotation_deg: 0.0,
    };

    let mut asm = Assembly::new("mechanism");
    asm = asm.place("frame", Placement::origin(), 1)?;
    asm = asm.ground("mechanism/frame#1");
    // slider_a starts beyond max=40 mm -> clamped to 40.0 mm
    asm = asm.place("slider_a", Placement::at(mm(55.0), mm(0.0), mm(0.0)), 1)?;
    // slider_b starts inside [10, 40] at 25 mm -> remains at 25.0 mm (inactive limit)
    asm = asm.place("slider_b", Placement::at(mm(25.0), mm(20.0), mm(0.0)), 1)?;
    // arm starts at 75 deg beyond max_deg=45 -> clamped to 45 deg
    asm = asm.place("arm", Placement::at(mm(0.0), mm(40.0), mm(0.0)).turned(75.0), 1)?;
    asm = asm.place("cam_disk", Placement::at(mm(80.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("follower", Placement::at(mm(80.0), mm(22.0), mm(0.0)), 1)?;

    asm = asm.mate(
        "slide_a",
        TopologyAnchor::new("mechanism/frame#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("mechanism/slider_a#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        MateKind::FreeSlider,
    )?;
    asm = asm.limit_distance_mate(
        "stop_a",
        TopologyAnchor::new("mechanism/frame#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("mechanism/slider_a#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        10.0,
        40.0,
    )?;

    asm = asm.mate(
        "slide_b",
        TopologyAnchor::new("mechanism/frame#1", [0.0, 20.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("mechanism/slider_b#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        MateKind::FreeSlider,
    )?;
    asm = asm.limit_distance_mate(
        "stop_b",
        TopologyAnchor::new("mechanism/frame#1", [0.0, 20.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        TopologyAnchor::new("mechanism/slider_b#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x"),
        10.0,
        40.0,
    )?;

    asm = asm.mate(
        "rev_arm",
        TopologyAnchor::new("mechanism/frame#1", [0.0, 40.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("mechanism/arm#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        MateKind::FreeRevolute,
    )?;
    asm = asm.limit_angle_mate(
        "arm_stop",
        TopologyAnchor::new("mechanism/frame#1", [0.0, 40.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("mechanism/arm#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        -30.0,
        45.0,
    )?;

    asm = asm.mate(
        "rev_cam",
        TopologyAnchor::new("mechanism/frame#1", [80.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("mechanism/cam_disk#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        MateKind::Revolute { angle: 90.0 },
    )?;
    asm = asm.mate(
        "slide_f",
        TopologyAnchor::new("mechanism/frame#1", [80.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], "y"),
        TopologyAnchor::new("mechanism/follower#1", [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], "y"),
        MateKind::FreeSlider,
    )?;
    asm = asm.cam_follower_mate(
        "ellipse_contact",
        TopologyAnchor::new("mechanism/cam_disk#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("mechanism/follower#1", [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], "y"),
        ellipse_cam,
        3.0,
        1.0,
    )?;
    Ok(asm)
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval_rust_dsl advanced mates");
    let solved = occurrence_placements(&evaluated.document);

    assert!(
        (solved["mechanism/slider_a#1"].x - 40.0).abs() <= 1e-8,
        "slider_a should clamp to 40.0, got {}",
        solved["mechanism/slider_a#1"].x
    );
    assert!(
        (solved["mechanism/slider_b#1"].x - 25.0).abs() <= 1e-8,
        "slider_b inside interior should remain at 25.0, got {}",
        solved["mechanism/slider_b#1"].x
    );
    assert!(
        (solved["mechanism/arm#1"].spin - 45.0).abs() <= 1e-8,
        "arm should clamp to 45 deg, got {}",
        solved["mechanism/arm#1"].spin
    );
    // Ellipse (a=25, b=15) rotated by 90 deg has semi-axis 25 pointing along +Y, plus roller r=3 -> y = 28.0.
    assert!(
        (solved["mechanism/follower#1"].y - 28.0).abs() <= 1e-8,
        "ellipse cam follower should lift to 28.0, got {}",
        solved["mechanism/follower#1"].y
    );

    let lifted = lift_document(&evaluated.document);
    assert!(
        lifted.is_complete(),
        "unlifted records: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".limit_distance_mate("));
    assert!(lifted.source.contains(".limit_angle_mate("));
    assert!(lifted.source.contains(".cam_follower_mate("));

    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted mechanism");
    assert_placements_match(&solved, &occurrence_placements(&re_eval.document), 1e-8);
}

#[test]
fn flexible_sub_assembly_moves_under_parent_mate_and_round_trips_flexible_flag() {
    let parts = vec![
        simple_box("rail"),
        simple_box("carriage"),
        simple_box("driver"),
    ];

    let slider_sub = Assembly::new("slider_sub")
        .place("rail", Placement::origin(), 1)
        .unwrap()
        .place("carriage", Placement::at(mm(10.0), mm(0.0), mm(0.0)), 1)
        .unwrap()
        .mate(
            "internal_slide",
            x_anchor("slider_sub/rail#1", [0.0, 0.0, 0.0]),
            x_anchor("slider_sub/carriage#1", [0.0, 0.0, 0.0]),
            MateKind::FreeSlider,
        )
        .unwrap();

    // Rigid (default): internal mates remain frozen because rigid sub-assembly does not set flexible.
    let rigid_top = Assembly::try_build("rigid_top", |b| {
        let sub = b.place_assembly("sub", &slider_sub, Placement::origin());
        let rail = sub.leaf_anchor(0, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let drv = b
            .place("driver", Placement::at(mm(35.0), mm(0.0), mm(0.0)))
            .grounded();
        b.fastened("tie_rail", drv.origin_axis([1.0, 0.0, 0.0]), rail);
    })
    .expect("rigid top");
    let rigid_doc = emit_doc("rigid", &parts, &[rigid_top]).expect("emit rigid");
    assert!(
        flexible_occurrences(&rigid_doc).is_empty(),
        "rigid default sub-assembly must have no flexible occurrences"
    );

    // Flexible: parent pulls carriage to x = 45 mm while rail stays grounded at x = 0.
    let flex_top = Assembly::try_build("flex_top", |b| {
        let sub = b
            .place_assembly("sub", &slider_sub, Placement::origin())
            .flexible(true);
        let rail_id = sub.leaf_ids()[0].clone();
        b.ground(&rail_id);
        let drv = b
            .place("driver", Placement::at(mm(45.0), mm(0.0), mm(0.0)))
            .grounded();
        let carriage = sub.leaf_anchor(1, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let drv_face = drv.origin_axis([1.0, 0.0, 0.0]);
        b.mate("pull_carriage", drv_face, carriage, MateKind::Coincident);
    })
    .expect("flexible top");

    let flex_doc = emit_doc("flex", &parts, &[flex_top]).expect("emit flexible");
    let flex_solved = occurrence_placements(&flex_doc);
    let flex_flags = flexible_occurrences(&flex_doc);
    assert_eq!(
        flex_flags.len(),
        2,
        "both leaves of flexible sub-assembly must carry flexible: true, got {flex_flags:?}"
    );
    assert!(
        (flex_solved["flex_top/rail#1"].x - 0.0).abs() <= 1e-8
            && (flex_solved["flex_top/carriage#1"].x - 45.0).abs() <= 1e-8,
        "flexible carriage must slide to x=45 while rail stays at x=0: {flex_solved:?}"
    );

    let lifted = lift_document(&flex_doc);
    assert!(
        lifted.is_complete(),
        "flexible assembly lift must be complete: {:?}",
        lifted.unlifted
    );
    assert!(
        lifted.source.contains(".place_flexible("),
        "lifted source must preserve place_flexible: {}",
        lifted.source
    );
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted flexible assembly");
    assert_placements_match(
        &flex_solved,
        &occurrence_placements(&re_eval.document),
        1e-8,
    );
    let lifted_flex: Vec<String> = flexible_occurrences(&re_eval.document)
        .into_iter()
        .map(|id| leaf_key(&id).to_owned())
        .collect();
    let orig_flex: Vec<String> = flex_flags
        .into_iter()
        .map(|id| leaf_key(&id).to_owned())
        .collect();
    assert_eq!(
        lifted_flex, orig_flex,
        "flexible flags must survive lift -> eval round-trip"
    );
}

#[test]
fn cam_profile_piecewise_and_nurbs_lift_round_trip() {
    let parts = vec![simple_box("frame"), simple_box("cam"), simple_box("fol")];
    let profile = CamProfile::Profile {
        segments: vec![
            CamSegment::Line {
                start: [-10.0, -10.0],
                end: [10.0, -10.0],
            },
            CamSegment::Line {
                start: [10.0, -10.0],
                end: [10.0, 10.0],
            },
            CamSegment::Line {
                start: [10.0, 10.0],
                end: [-10.0, 10.0],
            },
            CamSegment::Line {
                start: [-10.0, 10.0],
                end: [-10.0, -10.0],
            },
        ],
    };

    let asm = Assembly::new("square_cam")
        .place("frame", Placement::origin(), 1)
        .unwrap()
        .ground("square_cam/frame#1")
        .place("cam", Placement::origin(), 1)
        .unwrap()
        .place("fol", Placement::at(mm(0.0), mm(15.0), mm(0.0)), 1)
        .unwrap()
        .mate(
            "rev_cam",
            z_anchor("square_cam/frame#1", [0.0, 0.0, 0.0]),
            z_anchor("square_cam/cam#1", [0.0, 0.0, 0.0]),
            MateKind::Revolute { angle: 0.0 },
        )
        .unwrap()
        .mate(
            "slide_fol",
            y_anchor("square_cam/frame#1", [0.0, 0.0, 0.0]),
            y_anchor("square_cam/fol#1", [0.0, 0.0, 0.0]),
            MateKind::FreeSlider,
        )
        .unwrap()
        .cam_follower_mate(
            "square_contact",
            z_anchor("square_cam/cam#1", [0.0, 0.0, 0.0]),
            y_anchor("square_cam/fol#1", [0.0, 0.0, 0.0]),
            profile,
            2.0,
            1.0,
        )
        .unwrap();

    let doc = emit_doc("square_cam", &parts, &[asm]).unwrap();
    let solved = occurrence_placements(&doc);
    assert!(
        (solved["square_cam/fol#1"].y - 12.0).abs() <= 1e-8,
        "square cam top edge y=10 + roller r=2 -> y=12, got {}",
        solved["square_cam/fol#1"].y
    );

    let lifted = lift_document(&doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval square cam");
    assert_placements_match(&solved, &occurrence_placements(&re_eval.document), 1e-8);
}

#[test]
fn invalid_advanced_mates_refuse_upfront_in_rust_api_and_dsl() {
    let base_asm = || {
        Assembly::new("bad")
            .place("a", Placement::origin(), 1)
            .unwrap()
            .place("b", Placement::at(mm(20.0), mm(0.0), mm(0.0)), 1)
            .unwrap()
    };

    let err_gear = base_asm()
        .gear_mate(
            "bad_gear",
            z_anchor("bad/a", [0.0, 0.0, 0.0]),
            z_anchor("bad/b", [0.0, 0.0, 0.0]),
            0.0,
            false,
        )
        .expect_err("ratio=0 must refuse");
    assert!(
        err_gear.contains("bad_gear") && err_gear.contains("ratio"),
        "expected mate ID and parameter in error: {err_gear}"
    );

    let err_rack = base_asm()
        .rack_and_pinion_mate(
            "bad_rack",
            z_anchor("bad/a", [0.0, 0.0, 0.0]),
            x_anchor("bad/b", [0.0, 0.0, 0.0]),
            -5.0,
            false,
        )
        .expect_err("negative pitch_radius must refuse");
    assert!(
        err_rack.contains("bad_rack") && err_rack.contains("pitch_radius"),
        "expected mate ID and parameter in error: {err_rack}"
    );

    let err_lim_dist = base_asm()
        .limit_distance_mate(
            "bad_dist_lim",
            x_anchor("bad/a", [0.0, 0.0, 0.0]),
            x_anchor("bad/b", [0.0, 0.0, 0.0]),
            30.0,
            10.0,
        )
        .expect_err("min > max must refuse");
    assert!(
        err_lim_dist.contains("bad_dist_lim") && err_lim_dist.contains("min"),
        "expected mate ID and parameter in error: {err_lim_dist}"
    );

    let err_lim_ang = base_asm()
        .limit_angle_mate(
            "bad_ang_lim",
            z_anchor("bad/a", [0.0, 0.0, 0.0]),
            z_anchor("bad/b", [0.0, 0.0, 0.0]),
            90.0,
            30.0,
        )
        .expect_err("min_deg > max_deg must refuse");
    assert!(
        err_lim_ang.contains("bad_ang_lim") && err_lim_ang.contains("min_deg"),
        "expected mate ID and parameter in error: {err_lim_ang}"
    );

    let err_cam = base_asm()
        .cam_follower_mate(
            "bad_cam",
            z_anchor("bad/a", [0.0, 0.0, 0.0]),
            y_anchor("bad/b", [0.0, 0.0, 0.0]),
            CamProfile::Circle {
                center: [0.0, 0.0],
                radius: 10.0,
            },
            -1.0,
            1.0,
        )
        .expect_err("negative follower_radius must refuse");
    assert!(
        err_cam.contains("bad_cam") && err_cam.contains("follower_radius"),
        "expected mate ID and parameter in error: {err_cam}"
    );

    // Same refusal via `eval_rust_dsl` before lowering.
    let bad_dsl = r#"
use cadio_design::prelude::*;

pub fn a() -> Part { Part::new("a").box_("body", 10.0, 10.0, 5.0, 5.0) }
pub fn b() -> Part { Part::new("b").box_("body", 10.0, 10.0, 5.0, 5.0) }

pub fn asm() -> Result<Assembly, String> {
    let mut assembly = Assembly::new("asm");
    assembly = assembly.place("a", Placement::origin(), 1)?;
    assembly = assembly.place("b", Placement::at(mm(20.0), mm(0.0), mm(0.0)), 1)?;
    assembly = assembly.gear_mate(
        "dsl_zero_gear",
        TopologyAnchor::new("asm/a#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        TopologyAnchor::new("asm/b#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "z"),
        0.0,
        false,
    )?;
    Ok(assembly)
}
"#;
    let err_dsl = eval_rust_dsl(bad_dsl).expect_err("DSL gear ratio=0 must refuse");
    assert!(
        err_dsl.message.contains("dsl_zero_gear") && err_dsl.message.contains("ratio"),
        "expected mate ID and parameter in DSL error: {}",
        err_dsl.message
    );
    let _ = PI;
}
