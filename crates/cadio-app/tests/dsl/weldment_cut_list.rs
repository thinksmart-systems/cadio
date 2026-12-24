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

#[test]
fn cut_list_never_merges_parallel_and_opposing_45_deg_miters() {
    let w = Weldment::build("miter_orientation_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());

        // Opposing 45-deg miters (`\--/`): both mating legs go in `+Y`.
        let opp_rail = w.member("opp_rail", &sq, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
        let opp_left = w.member("opp_left", &sq, [0.0, 0.0, 0.0], [0.0, 180.0, 0.0]);
        let opp_right = w.member("opp_right", &sq, [300.0, 0.0, 0.0], [300.0, 180.0, 0.0]);
        w.trim(&opp_rail, &opp_left, JointKind::Miter);
        w.trim(&opp_rail, &opp_right, JointKind::Miter);

        // Parallel 45-deg miters (`/--/`): left leg goes in `+Y`, right leg goes in `-Y`.
        let par_rail = w.member("par_rail", &sq, [0.0, 400.0, 0.0], [300.0, 400.0, 0.0]);
        let par_left = w.member("par_left", &sq, [0.0, 400.0, 0.0], [0.0, 580.0, 0.0]);
        let par_right = w.member("par_right", &sq, [300.0, 400.0, 0.0], [300.0, 220.0, 0.0]);
        w.trim(&par_rail, &par_left, JointKind::Miter);
        w.trim(&par_rail, &par_right, JointKind::Miter);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let cut_json = registry
        .call("observe.cut_list", json!({}), &mut session, &ui)
        .expect("observe.cut_list");
    let cut_list: CutListResult =
        serde_json::from_value(cut_json.result).expect("decode CutListResult");

    // Both `opp_rail` and `par_rail` are 340 mm long SHS 40x40x3 with 45 deg miters on both ends,
    // but their relative miter orientations differ (`\--/` vs `/--/`), so they MUST NOT merge.
    let rails: Vec<_> = cut_list
        .items
        .iter()
        .filter(|i| i.profile == "SHS 40x40x3" && (i.length_mm - 340.0).abs() < 1.0)
        .collect();
    assert_eq!(
        rails.len(),
        2,
        "opposing and parallel 45-deg mitered tubes must NEVER merge: {rails:?}"
    );
    assert_eq!(rails[0].quantity, 1);
    assert_eq!(rails[1].quantity, 1);
    assert_ne!(
        (&rails[0].start_treatment, &rails[0].end_treatment),
        (&rails[1].start_treatment, &rails[1].end_treatment)
    );
}

#[test]
fn cut_list_never_merges_different_unnamed_custom_profiles() {
    let w = Weldment::build("custom_profile_check", |w| {
        let custom_sq =
            Profile::from_points([[-15.0, -15.0], [15.0, -15.0], [15.0, 15.0], [-15.0, 15.0]])
                .close()
                .expect("close custom_sq");
        let custom_rect =
            Profile::from_points([[-20.0, -10.0], [20.0, -10.0], [20.0, 10.0], [-20.0, 10.0]])
                .close()
                .expect("close custom_rect");

        w.member("sq_a", &custom_sq, [0.0, 0.0, 0.0], [250.0, 0.0, 0.0]);
        w.member("sq_b", &custom_sq, [0.0, 60.0, 0.0], [250.0, 60.0, 0.0]);
        w.member(
            "rect_a",
            &custom_rect,
            [0.0, 120.0, 0.0],
            [250.0, 120.0, 0.0],
        );
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let cut_json = registry
        .call("observe.cut_list", json!({}), &mut session, &ui)
        .expect("observe.cut_list");
    let cut_list: CutListResult =
        serde_json::from_value(cut_json.result).expect("decode CutListResult");

    assert_eq!(
        cut_list.items.len(),
        2,
        "distinct unnamed custom profiles must NOT collapse into one group: {cut_list:?}"
    );
    let mut quantities: Vec<usize> = cut_list.items.iter().map(|i| i.quantity).collect();
    quantities.sort_unstable();
    assert_eq!(quantities, vec![1, 2]);
    assert_ne!(cut_list.items[0].profile, cut_list.items[1].profile);
}

#[test]
fn updating_weldment_member_param_updates_geometry_and_cut_list() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 200.0..800.0)]
const SPAN: f64 = 400.0;
#[param(range = 25.0..60.0)]
const TUBE_SIZE: f64 = 40.0;

pub fn parametric_beam() -> Weldment {
    Weldment::build("parametric_beam", |w| {
        let sq = Profile::square_tube(TUBE_SIZE.mm(), 3.0.mm(), 0.0.mm());
        w.member("beam", &sq, [0.0, 0.0, 0.0], [SPAN, 0.0, 0.0]);
    })
}
"#;

    let mut doc = cadio_design::eval_rust_dsl(source)
        .expect("eval parametric weldment")
        .document;
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);

    let session_before = program::replay(&registry, &doc).expect("replay initial weldment");
    let cut_before = session_before.cut_list();
    assert_eq!(cut_before.items.len(), 1);
    assert_eq!(cut_before.items[0].profile, "SHS 40x40x3");
    assert!((cut_before.items[0].length_mm - 400.0).abs() < 0.2);

    doc.parameters.insert("SPAN".to_owned(), "600".to_owned());
    doc.parameters
        .insert("TUBE_SIZE".to_owned(), "50".to_owned());
    doc.resolve_bindings().expect("resolve updated params");

    let session_after = program::replay(&registry, &doc).expect("replay updated weldment");
    let cut_after = session_after.cut_list();
    assert_eq!(cut_after.items.len(), 1);
    assert_eq!(
        cut_after.items[0].profile, "SHS 50x50x3",
        "profile designation must refresh after TUBE_SIZE param update: {cut_after:?}"
    );
    assert_eq!(cut_after.stock_totals[0].profile, "SHS 50x50x3");
    assert!(
        (cut_after.items[0].length_mm - 600.0).abs() < 0.2,
        "cut length must reflect updated SPAN param: {cut_after:?}"
    );
    assert!(
        cut_after.items[0].mass_g > cut_before.items[0].mass_g * 1.5,
        "mass must reflect both longer SPAN and larger TUBE_SIZE: before={}, after={}",
        cut_before.items[0].mass_g,
        cut_after.items[0].mass_g
    );
}

#[test]
fn hidden_members_stay_in_cut_list_and_bom_while_suppressed_are_excluded() {
    let w = Weldment::build("visibility_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        w.member("m1", &sq, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
        w.member("m2", &sq, [0.0, 100.0, 0.0], [300.0, 100.0, 0.0]);
    });

    let (registry, mut session, ui) = replay_weldment(&w);

    // Hide m2: must remain in observe.cut_list and observe.bom
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": "visibility_check/m2", "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide m2");
    let cut_hidden: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list after hide")
            .result,
    )
    .expect("decode CutListResult");
    assert_eq!(cut_hidden.items.len(), 1);
    assert_eq!(
        cut_hidden.items[0].quantity, 2,
        "hidden member must remain in cut list"
    );
    let bom_hidden: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom after hide")
            .result,
    )
    .expect("decode BomRow list");
    assert_eq!(
        bom_hidden[0].quantity, 2,
        "hidden member must remain in BOM"
    );

    // Suppress m2: must be excluded from observe.cut_list and observe.bom
    registry
        .call(
            "doc.set_suppressed",
            json!({ "id": "visibility_check/m2", "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress m2");
    let cut_suppressed: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list after suppress")
            .result,
    )
    .expect("decode CutListResult");
    assert_eq!(cut_suppressed.items.len(), 1);
    assert_eq!(
        cut_suppressed.items[0].quantity, 1,
        "suppressed member must be excluded from cut list"
    );
    let bom_suppressed: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom after suppress")
            .result,
    )
    .expect("decode BomRow list");
    assert_eq!(
        bom_suppressed[0].quantity, 1,
        "suppressed member must be excluded from BOM"
    );
}

#[test]
fn acute_20_deg_miter_produces_clean_full_miter_cut() {
    let w = Weldment::build("acute_20_miter", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        let leg_a = w.member("leg_a", &sq, [0.0, 0.0, 0.0], [500.0, 0.0, 0.0]);
        let angle = 20.0_f64.to_radians();
        let leg_b = w.member(
            "leg_b",
            &sq,
            [0.0, 0.0, 0.0],
            [500.0 * angle.cos(), 500.0 * angle.sin(), 0.0],
        );
        w.trim(&leg_a, &leg_b, JointKind::Miter);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");

    assert_eq!(cut.items.len(), 1);
    assert_eq!(cut.items[0].quantity, 2);
    // 20 deg corner -> 10 deg half-angle -> 80 deg miter angle from spine normal
    assert!(
        cut.items[0].start_treatment.starts_with("miter(80.0deg")
            || cut.items[0].end_treatment.starts_with("miter(80.0deg"),
        "expected clean 80.0deg miter on acute 20deg corner, got {:?}",
        cut.items[0]
    );
}

#[test]
fn asymmetric_unequal_angle_iron_opposite_miter_slopes_never_merge() {
    let w = Weldment::build("asymmetric_angle_miter", |w| {
        let angle = Profile::angle_iron(60.0.mm(), 40.0.mm(), 5.0.mm());

        // Member A: mitered at +45 deg in +u (`[1, 0, 0]` vs `[0, 1, 0]`)
        let a = w.member("a", &angle, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
        let a_mate = w.member("a_mate", &angle, [0.0, 0.0, 0.0], [0.0, 200.0, 0.0]);
        w.trim(&a, &a_mate, JointKind::Miter);

        // Member B: same length & profile, but mitered on the opposite side (`-u` / `-Y` mate)
        let b = w.member("b", &angle, [0.0, 300.0, 0.0], [300.0, 300.0, 0.0]);
        let b_mate = w.member("b_mate", &angle, [0.0, 300.0, 0.0], [0.0, 100.0, 0.0]);
        w.trim(&b, &b_mate, JointKind::Miter);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");

    let long_angles: Vec<_> = cut
        .items
        .iter()
        .filter(|i| i.profile == "L 60x40x5" && i.length_mm > 280.0)
        .collect();
    assert_eq!(
        long_angles.len(),
        2,
        "asymmetric unequal-leg angle irons with opposite miter slopes must NOT merge: {long_angles:?}"
    );
    assert_eq!(long_angles[0].quantity, 1);
    assert_eq!(long_angles[1].quantity, 1);
}

#[test]
fn weldment_plates_appear_in_bom_while_excluded_from_linear_cut_list_stock() {
    let w = Weldment::build("plates_bom", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        w.member("beam", &sq, [0.0, 0.0, 0.0], [400.0, 0.0, 0.0]);
        w.gusset(
            "g1",
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            50.0.mm(),
            50.0.mm(),
            6.0.mm(),
        );
        w.base_plate(
            "bp1",
            [400.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            80.0.mm(),
            80.0.mm(),
            8.0.mm(),
        );
    });

    let (registry, mut session, ui) = replay_weldment(&w);

    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");
    assert_eq!(
        cut.items.len(),
        1,
        "plates must stay excluded from linear cut_list: {cut:?}"
    );
    assert_eq!(cut.stock_totals.len(), 1);
    assert_eq!(cut.stock_totals[0].profile, "SHS 40x40x3");

    let bom: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom")
            .result,
    )
    .expect("decode BomRow list");
    assert!(
        bom.iter()
            .any(|r| r.profile.as_deref() == Some("GUSSET 50x50x6") && r.quantity == 1),
        "gusset must appear in observe.bom: {bom:?}"
    );
    assert!(
        bom.iter()
            .any(|r| r.profile.as_deref() == Some("PLATE 80x80x8") && r.quantity == 1),
        "base_plate must appear in observe.bom: {bom:?}"
    );
}
