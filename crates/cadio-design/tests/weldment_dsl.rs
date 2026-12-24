use cadio_design::eval_rust_dsl;
use cadio_design::prelude::*;
use cadio_model::commands::{COPE_MEMBER, TRIM_MEMBER, WELD_CALLOUT, WELD_MEMBER};

#[test]
fn fluent_weldment_build_lowers_members_trims_plates_and_callouts() {
    let w = Weldment::build("test_frame", |w| {
        w.material(Material::CastIron);
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 3.0.mm());
        let pipe = Profile::round_tube(28.0.mm(), 2.5.mm());
        let brace_pipe = Profile::round_tube(22.0.mm(), 2.5.mm());

        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
        let left = w.member("left", &sq, [0.0, 0.0, 0.0], [0.0, 200.0, 0.0]);
        let cross = w.member("cross", &sq, [0.0, 100.0, 0.0], [300.0, 100.0, 0.0]);
        let post = w.member("post", &pipe, [0.0, 100.0, 20.0], [0.0, 100.0, 200.0]);
        let brace = w.member(
            "brace",
            &brace_pipe,
            [0.0, 100.0, 120.0],
            [120.0, 100.0, 120.0],
        );

        w.trim(&front, &left, JointKind::Miter);
        w.trim(&cross, &left, JointKind::Butt);
        w.trim(&brace, &post, JointKind::Cope);
        let _gusset = w.gusset(
            "g1",
            [20.0, 20.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            40.0.mm(),
            40.0.mm(),
            5.0.mm(),
        );
        let _cap = w.end_cap(
            "cap1",
            [0.0, 100.0, 200.0],
            [0.0, 0.0, 1.0],
            28.0.mm(),
            28.0.mm(),
            4.0.mm(),
        );
        let _bp = w.base_plate(
            "bp1",
            [150.0, 100.0, 20.0],
            [0.0, 0.0, 1.0],
            80.0.mm(),
            80.0.mm(),
            6.0.mm(),
        );

        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: Some(50.0),
            length_mm: Some(25.0),
            all_around: true,
            field_weld: false,
            target_bodies: vec![front.id().to_owned(), left.id().to_owned()],
            anchor_edge: Some("corner_fl".to_owned()),
        });
    });

    let doc = w.to_document();
    let members: Vec<_> = doc
        .program
        .iter()
        .filter(|r| r.command == WELD_MEMBER)
        .collect();
    assert_eq!(
        members.len(),
        8,
        "5 structural members + gusset + end_cap + base_plate"
    );

    // Mitered `front` and `left` should have automatic raw stock extension at their shared corner.
    let front_rec = members
        .iter()
        .find(|r| r.id == "test_frame/front")
        .expect("front member record");
    assert!(
        front_rec.params["extend_start_mm"].as_f64().unwrap_or(0.0) > 40.0,
        "mitered start end must carry stock extension"
    );
    assert_eq!(front_rec.params["profile_spec"], "SHS 40x40x3 R3");

    assert_eq!(
        doc.program
            .iter()
            .filter(|r| r.command == TRIM_MEMBER)
            .count(),
        2
    );
    assert_eq!(
        doc.program
            .iter()
            .filter(|r| r.command == COPE_MEMBER)
            .count(),
        1
    );
    let callouts: Vec<_> = doc
        .program
        .iter()
        .filter(|r| r.command == WELD_CALLOUT)
        .collect();
    assert_eq!(callouts.len(), 1);
    assert_eq!(
        callouts[0].params["target_bodies"],
        serde_json::json!(["test_frame/front", "test_frame/left"])
    );

    // Canonical .cadio text round-trip preserves all weldment records.
    let text = doc.to_text();
    let parsed = cadio_model::Document::parse(&text).expect("parse canonical .cadio");
    assert_eq!(parsed.program.len(), doc.program.len());
}

#[test]
fn eval_rust_dsl_evaluates_robot_chassis_weldment_showcase() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let showcase_path = manifest_dir.join("../../examples/showcase/robot_chassis_weldment.rs");
    let source = std::fs::read_to_string(&showcase_path)
        .expect("read examples/showcase/robot_chassis_weldment.rs");
    let evaluated = eval_rust_dsl(&source).expect("eval_rust_dsl on robot_chassis_weldment.rs");
    let doc = evaluated.document;

    assert_eq!(doc.name, "robot_chassis");
    assert!(
        doc.program
            .iter()
            .filter(|r| r.command == WELD_MEMBER)
            .count()
            >= 15,
        "expected rails, cross-members, roll-bar, stays, caps, gussets, and base plates"
    );
    assert!(
        doc.program
            .iter()
            .filter(|r| r.command == TRIM_MEMBER)
            .count()
            >= 10,
        "expected miter and butt trims"
    );
    assert!(
        doc.program
            .iter()
            .filter(|r| r.command == COPE_MEMBER)
            .count()
            >= 4,
        "expected saddle copes on roll-bar crossbar and stays"
    );
    assert_eq!(
        doc.program
            .iter()
            .filter(|r| r.command == WELD_CALLOUT)
            .count(),
        5,
        "expected 5 AWS A2.4 weld callouts"
    );
}

#[test]
fn eval_rust_dsl_preserves_param_bindings_on_weldment_members() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 200.0..800.0)]
const SPAN: f64 = 400.0;
#[param(range = 20.0..80.0)]
const TUBE_SIZE: f64 = 40.0;
#[param(range = 2.0..6.0)]
const WALL: f64 = 3.0;
#[param(range = 0.0..90.0)]
const ROLL: f64 = 15.0;
#[param(range = 20.0..60.0)]
const PIPE_OD: f64 = 30.0;

pub fn param_frame() -> Weldment {
    Weldment::build("param_frame", |w| {
        let sq = Profile::square_tube(TUBE_SIZE.mm(), WALL.mm(), 0.0.mm());
        let pipe = Profile::round_tube(PIPE_OD.mm(), WALL.mm());
        w.member_rolled("rail", &sq, [0.0, 0.0, 0.0], [SPAN, 0.0, 0.0], ROLL.deg());
        w.member("pipe", &pipe, [0.0, 100.0, 0.0], [SPAN, 100.0, 0.0]);
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval_rust_dsl on parameterized weldment");
    let mut doc = evaluated.document;

    assert!(
        doc.bindings.contains_key("param_frame/rail.end[0]"),
        "missing end[0] binding: {:?}",
        doc.bindings
    );
    assert!(
        doc.bindings.contains_key("param_frame/rail.roll_deg"),
        "missing roll_deg binding: {:?}",
        doc.bindings
    );
    assert!(
        doc.bindings.contains_key("param_frame/rail.points[0][0]"),
        "missing square_tube outer point binding: {:?}",
        doc.bindings
    );
    assert!(
        doc.bindings.contains_key("param_frame/rail.holes[0][0][0]"),
        "missing square_tube hole point binding: {:?}",
        doc.bindings
    );
    assert!(
        doc.bindings.contains_key("param_frame/pipe.circle_radius"),
        "missing round_tube circle_radius binding: {:?}",
        doc.bindings
    );
    assert!(
        doc.bindings.contains_key("param_frame/pipe.inner_radius"),
        "missing round_tube inner_radius binding: {:?}",
        doc.bindings
    );

    // Update #[param] values and re-resolve document bindings.
    doc.parameters.insert("SPAN".to_owned(), "550".to_owned());
    doc.parameters
        .insert("TUBE_SIZE".to_owned(), "50".to_owned());
    doc.parameters.insert("ROLL".to_owned(), "30".to_owned());
    doc.parameters.insert("PIPE_OD".to_owned(), "40".to_owned());
    doc.resolve_bindings().expect("resolve updated bindings");

    let rail = doc
        .program
        .iter()
        .find(|r| r.id == "param_frame/rail")
        .expect("rail record");
    assert_eq!(rail.params["end"][0].as_f64(), Some(550.0));
    assert_eq!(rail.params["roll_deg"].as_f64(), Some(30.0));
    assert_eq!(rail.params["points"][0][0].as_f64(), Some(-25.0));
    assert_eq!(rail.params["holes"][0][0][0].as_f64(), Some(-22.0));

    let pipe = doc
        .program
        .iter()
        .find(|r| r.id == "param_frame/pipe")
        .expect("pipe record");
    assert_eq!(pipe.params["end"][0].as_f64(), Some(550.0));
    assert_eq!(pipe.params["circle_radius"].as_f64(), Some(20.0));
    assert_eq!(pipe.params["inner_radius"].as_f64(), Some(17.0));
}

#[test]
fn unnamed_custom_profiles_produce_distinct_deterministic_fingerprints() {
    let custom_a =
        Profile::from_points([[-15.0, -15.0], [15.0, -15.0], [15.0, 15.0], [-15.0, 15.0]])
            .close()
            .expect("close custom_a");
    let custom_a_dup =
        Profile::from_points([[-15.0, -15.0], [15.0, -15.0], [15.0, 15.0], [-15.0, 15.0]])
            .close()
            .expect("close custom_a_dup");
    let custom_b =
        Profile::from_points([[-20.0, -10.0], [20.0, -10.0], [20.0, 10.0], [-20.0, 10.0]])
            .close()
            .expect("close custom_b");

    assert!(custom_a.profile_spec().starts_with("CUSTOM("));
    assert_eq!(custom_a.profile_spec(), custom_a_dup.profile_spec());
    assert_ne!(custom_a.profile_spec(), custom_b.profile_spec());
}

#[test]
fn acute_miter_joint_computes_angle_aware_stock_extension() {
    let w = Weldment::build("acute_miter", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let leg_a = w.member("leg_a", &sq, [0.0, 0.0, 0.0], [500.0, 0.0, 0.0]);
        let angle = 15.0_f64.to_radians();
        let leg_b = w.member(
            "leg_b",
            &sq,
            [0.0, 0.0, 0.0],
            [500.0 * angle.cos(), 500.0 * angle.sin(), 0.0],
        );
        w.trim(&leg_a, &leg_b, JointKind::Miter);
    });

    let doc = w.to_document();
    let leg_a = doc
        .program
        .iter()
        .find(|r| r.id == "acute_miter/leg_a")
        .expect("leg_a record");
    let ext = leg_a.params["extend_start_mm"].as_f64().unwrap_or(0.0);
    let min_required = (20.0_f64 * 2.0_f64.sqrt()) / (7.5_f64.to_radians().tan());
    assert!(
        ext > min_required,
        "15-deg acute miter requires extend_start_mm > {min_required:.1}mm, got {ext:.1}mm"
    );
}

#[test]
fn eval_rust_dsl_preserves_param_bindings_on_gussets_and_plates() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 20.0..120.0)]
const GUSSET_LEG: f64 = 40.0;
#[param(range = 3.0..20.0)]
const PLATE_THICK: f64 = 6.0;
#[param(range = 40.0..200.0)]
const PLATE_W: f64 = 80.0;

pub fn plate_params() -> Weldment {
    Weldment::build("plate_params", |w| {
        w.gusset(
            "g1",
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            GUSSET_LEG.mm(),
            GUSSET_LEG.mm(),
            PLATE_THICK.mm(),
        );
        w.base_plate(
            "bp1",
            [100.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            PLATE_W.mm(),
            60.0.mm(),
            PLATE_THICK.mm(),
        );
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval_rust_dsl on plate_params");
    let mut doc = evaluated.document;

    assert!(doc.bindings.contains_key("plate_params/g1.start[2]"));
    assert!(doc.bindings.contains_key("plate_params/g1.end[2]"));
    assert!(doc.bindings.contains_key("plate_params/g1.points[1][0]"));
    assert!(doc.bindings.contains_key("plate_params/g1.points[2][1]"));
    assert!(doc.bindings.contains_key("plate_params/bp1.end[2]"));
    assert!(doc.bindings.contains_key("plate_params/bp1.points[1][0]"));

    doc.parameters
        .insert("GUSSET_LEG".to_owned(), "75".to_owned());
    doc.parameters
        .insert("PLATE_THICK".to_owned(), "12".to_owned());
    doc.parameters
        .insert("PLATE_W".to_owned(), "120".to_owned());
    doc.resolve_bindings()
        .expect("resolve updated plate params");

    let g1 = doc
        .program
        .iter()
        .find(|r| r.id == "plate_params/g1")
        .expect("g1 record");
    assert_eq!(g1.params["start"][2].as_f64(), Some(-6.0));
    assert_eq!(g1.params["end"][2].as_f64(), Some(6.0));
    assert_eq!(g1.params["points"][1][0].as_f64(), Some(75.0));
    assert_eq!(g1.params["points"][2][1].as_f64(), Some(75.0));

    let bp1 = doc
        .program
        .iter()
        .find(|r| r.id == "plate_params/bp1")
        .expect("bp1 record");
    assert_eq!(bp1.params["end"][2].as_f64(), Some(12.0));
    assert_eq!(bp1.params["points"][1][0].as_f64(), Some(60.0));
}

#[test]
fn weld_callout_params_preserve_bindings_and_update_on_resolve() {
    let source = r#"
#[param]
const WELD_SIZE: f64 = 5.0;
#[param]
const WELD_PITCH: f64 = 50.0;
#[param]
const WELD_LEN: f64 = 25.0;

pub fn build() -> Weldment {
    Weldment::build("callout_params", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let a = w.member("a", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        let b = w.member("b", &sq, [0.0, 0.0, 0.0], [0.0, 200.0, 0.0]);
        w.weld_callout(WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: WELD_SIZE,
            pitch_mm: Some(WELD_PITCH),
            length_mm: Some(WELD_LEN),
            all_around: false,
            field_weld: false,
            target_bodies: vec![a, b],
            anchor_edge: None,
        });
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval_rust_dsl on callout_params");
    let mut doc = evaluated.document;

    assert!(doc.bindings.contains_key("callout_params/weld#0.size_mm"));
    assert!(doc.bindings.contains_key("callout_params/weld#0.pitch_mm"));
    assert!(doc.bindings.contains_key("callout_params/weld#0.length_mm"));

    doc.parameters
        .insert("WELD_SIZE".to_owned(), "8".to_owned());
    doc.parameters
        .insert("WELD_PITCH".to_owned(), "75".to_owned());
    doc.parameters
        .insert("WELD_LEN".to_owned(), "30".to_owned());
    doc.resolve_bindings()
        .expect("resolve updated weld callout params");

    let rec = doc
        .program
        .iter()
        .find(|r| r.id == "callout_params/weld#0")
        .expect("weld#0 record");
    assert_eq!(rec.params["size_mm"].as_f64(), Some(8.0));
    assert_eq!(rec.params["pitch_mm"].as_f64(), Some(75.0));
    assert_eq!(rec.params["length_mm"].as_f64(), Some(30.0));
}
