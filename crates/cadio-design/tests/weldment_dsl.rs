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
