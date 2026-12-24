use cadio_app::session::{
    BomRow, ParamCheck, Registry, Session, UiSnapshot, builtin, builtin::FactsResult, program,
    weldment::CutListResult,
};
use cadio_design::prelude::*;
use cadio_model::{WeldCallout, WeldKind, WeldStandard};
use serde_json::json;

fn replay_weldment(weldment: &Weldment) -> (Registry, Session, UiSnapshot) {
    let doc = weldment.to_document();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let session = program::replay(&registry, &doc).expect("replay weldment document");
    (registry, session, ui)
}

#[test]
fn cut_list_groups_identical_members_and_never_merges_differently_coped_or_mitered_branches() {
    let w = Weldment::build("cut_list_check", |w| {
        w.material(Material::CastIron);
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let main_a = Profile::round_tube(32.0.mm(), 2.5.mm());
        let main_b = Profile::round_tube(44.0.mm(), 3.0.mm());
        let branch = Profile::round_tube(20.0.mm(), 2.0.mm());

        // Pair of identical 45-degree mitered perimeter rails (length 440 mm) -> MUST group (qty = 2)
        let front = w.member("front", &sq, [0.0, 0.0, 0.0], [400.0, 0.0, 0.0]);
        let rear = w.member("rear", &sq, [0.0, 300.0, 0.0], [400.0, 300.0, 0.0]);
        let left = w.member("left", &sq, [0.0, 0.0, 0.0], [0.0, 300.0, 0.0]);
        let right = w.member("right", &sq, [400.0, 0.0, 0.0], [400.0, 300.0, 0.0]);
        w.trim(&front, &left, JointKind::Miter);
        w.trim(&front, &right, JointKind::Miter);
        w.trim(&rear, &left, JointKind::Miter);
        w.trim(&rear, &right, JointKind::Miter);

        // Two primary round tubes of DIFFERENT outer diameters (R16 vs R22)
        let post_small = w.member(
            "post_small",
            &main_a,
            [0.0, 150.0, 20.0],
            [0.0, 150.0, 220.0],
        );
        let post_large = w.member(
            "post_large",
            &main_b,
            [400.0, 150.0, 20.0],
            [400.0, 150.0, 220.0],
        );

        // Two branches of the SAME profile (`CHS 20x2`) and SAME nominal length, but coped to
        // different target radii (R16 vs R22) -> MUST NOT merge!
        let br_small = w.member(
            "br_small",
            &branch,
            [0.0, 150.0, 120.0],
            [150.0, 150.0, 120.0],
        );
        let br_large = w.member(
            "br_large",
            &branch,
            [400.0, 150.0, 120.0],
            [250.0, 150.0, 120.0],
        );
        w.trim(&br_small, &post_small, JointKind::Cope);
        w.trim(&br_large, &post_large, JointKind::Cope);

        w.weld_callout(WeldCallout {
            standard: WeldStandard::Iso2553,
            kind: WeldKind::Fillet,
            size_mm: 3.5,
            pitch_mm: None,
            length_mm: None,
            all_around: true,
            field_weld: false,
            target_bodies: vec![br_small.id().to_owned(), post_small.id().to_owned()],
            anchor_edge: Some("saddle_small".to_owned()),
        });
    });

    let (registry, mut session, ui) = replay_weldment(&w);

    // 1. Verify observe.cut_list deterministic grouping
    let cut_json = registry
        .call("observe.cut_list", json!({}), &mut session, &ui)
        .expect("observe.cut_list");
    let cut_list: CutListResult =
        serde_json::from_value(cut_json.result).expect("decode CutListResult");

    let long_rails: Vec<_> = cut_list
        .items
        .iter()
        .filter(|i| i.profile == "SHS 40x40x3" && (i.length_mm - 440.0).abs() < 0.5)
        .collect();
    assert_eq!(
        long_rails.len(),
        1,
        "front & rear identical mitered rails must group: {cut_list:?}"
    );
    assert_eq!(long_rails[0].quantity, 2);
    assert!(long_rails[0].start_treatment.starts_with("miter(45.0deg"));
    assert!(long_rails[0].end_treatment.starts_with("miter(45.0deg"));
    assert!(long_rails[0].mass_g > 0.0);

    let short_rails: Vec<_> = cut_list
        .items
        .iter()
        .filter(|i| i.profile == "SHS 40x40x3" && (i.length_mm - 340.0).abs() < 0.5)
        .collect();
    assert_eq!(
        short_rails.len(),
        1,
        "left & right identical mitered rails must group"
    );
    assert_eq!(short_rails[0].quantity, 2);

    let coped_branches: Vec<_> = cut_list
        .items
        .iter()
        .filter(|i| i.profile == "CHS 20x2")
        .collect();
    assert_eq!(
        coped_branches.len(),
        2,
        "differently coped branches (R16 vs R22) must NEVER merge: {coped_branches:?}"
    );
    assert_eq!(coped_branches[0].quantity, 1);
    assert_eq!(coped_branches[1].quantity, 1);
    assert_ne!(
        (
            &coped_branches[0].start_treatment,
            &coped_branches[0].end_treatment
        ),
        (
            &coped_branches[1].start_treatment,
            &coped_branches[1].end_treatment
        )
    );

    // Stock totals aggregate by profile
    let shs_total = cut_list
        .stock_totals
        .iter()
        .find(|t| t.profile == "SHS 40x40x3")
        .expect("SHS stock total");
    assert_eq!(shs_total.count, 4);
    assert!((shs_total.total_length_mm - 1560.0).abs() < 1.0);

    // 2. Verify observe.bom integrates cut-list metadata
    let bom_json = registry
        .call("observe.bom", json!({}), &mut session, &ui)
        .expect("observe.bom");
    let bom: Vec<BomRow> = serde_json::from_value(bom_json.result).expect("decode BomRow list");
    assert!(
        bom.iter()
            .any(|row| row.profile.as_deref() == Some("SHS 40x40x3")
                && row.quantity == 2
                && row.cut_length_mm.is_some()),
        "observe.bom must expose cut-list metadata: {bom:?}"
    );

    // 3. Verify observe.facts exposes weld_callouts
    let facts_json = registry
        .call("observe.facts", json!({}), &mut session, &ui)
        .expect("observe.facts");
    let facts: FactsResult = serde_json::from_value(facts_json.result).expect("decode FactsResult");
    assert_eq!(facts.weld_callouts.len(), 1);
    assert_eq!(facts.weld_callouts[0].standard, WeldStandard::Iso2553);
    assert_eq!(facts.weld_callouts[0].kind, WeldKind::Fillet);
    assert!((facts.weld_callouts[0].size_mm - 3.5).abs() < 1e-9);

    // 4. Verify .cadio save/open round-trip preserves WeldCallout metadata & cut list identically
    let tmp_dir = std::env::temp_dir();
    let initial_path = tmp_dir.join(format!("cadio-weldment-init-{}.cadio", std::process::id()));
    let saved_path = tmp_dir.join(format!("cadio-weldment-saved-{}.cadio", std::process::id()));
    std::fs::write(&initial_path, w.to_document().to_text()).expect("write initial .cadio");

    let mut io_session = Session::new();
    registry
        .call(
            "doc.open",
            json!({ "path": initial_path.display().to_string() }),
            &mut io_session,
            &ui,
        )
        .expect("doc.open initial .cadio");
    registry
        .call(
            "doc.save",
            json!({ "path": saved_path.display().to_string() }),
            &mut io_session,
            &ui,
        )
        .expect("doc.save .cadio");

    let mut reopened_session = Session::new();
    registry
        .call(
            "doc.open",
            json!({ "path": saved_path.display().to_string() }),
            &mut reopened_session,
            &ui,
        )
        .expect("doc.open saved .cadio");
    let _ = std::fs::remove_file(&initial_path);
    let _ = std::fs::remove_file(&saved_path);

    assert_eq!(reopened_session.weld_callouts(), session.weld_callouts());
    assert_eq!(reopened_session.cut_list(), cut_list);
}
