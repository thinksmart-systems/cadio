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

#[test]
fn resizing_parameterized_mitered_tube_recomputes_extension_and_produces_clean_miter() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 30.0..250.0)]
const TUBE_SIZE: f64 = 40.0;

pub fn miter_resize() -> Weldment {
    Weldment::build("miter_resize", |w| {
        let sq = Profile::square_tube(TUBE_SIZE.mm(), 5.0.mm(), 0.0.mm());
        let a = w.member("a", &sq, [0.0, 0.0, 0.0], [600.0, 0.0, 0.0]);
        let b = w.member("b", &sq, [0.0, 0.0, 0.0], [0.0, 600.0, 0.0]);
        w.trim(&a, &b, JointKind::Miter);
    })
}
"#;

    let mut doc = cadio_design::eval_rust_dsl(source)
        .expect("eval miter_resize")
        .document;
    doc.parameters
        .insert("TUBE_SIZE".to_owned(), "200".to_owned());
    doc.resolve_bindings().expect("resolve TUBE_SIZE=200");

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let session = program::replay(&registry, &doc).expect("replay resized mitered weldment");
    let cut = session.cut_list();
    assert_eq!(cut.items.len(), 1);
    assert_eq!(cut.items[0].profile, "SHS 200x200x5");
    assert_eq!(cut.items[0].quantity, 2);
    // 600mm centerline + 100mm half-width on outer corner = 700mm clean 45-deg miter!
    assert!(
        (cut.items[0].length_mm - 700.0).abs() < 1.0,
        "expected 700mm clean miter length for 200mm tube, got {:?}",
        cut.items[0]
    );
    assert!(
        cut.items[0].start_treatment.starts_with("miter(45.0deg")
            || cut.items[0].end_treatment.starts_with("miter(45.0deg"),
        "expected clean 45-deg miter after resize: {:?}",
        cut.items[0]
    );
}

#[test]
fn placed_occurrences_multiply_cut_list_and_bom_without_duplicates() {
    let w = Weldment::build("occ_weldment", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        w.member("rail", &sq, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
    });
    let (registry, mut session, ui) = replay_weldment(&w);

    registry
        .call(
            "doc.occurrence",
            json!({
                "definition": "occ_weldment/rail",
                "x": 0.0,
                "y": 100.0,
                "z": 0.0,
                "quantity": 4
            }),
            &mut session,
            &ui,
        )
        .expect("place occurrence");

    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");
    assert_eq!(cut.items.len(), 1);
    assert_eq!(cut.items[0].quantity, 4);
    assert_eq!(cut.stock_totals[0].count, 4);
    assert!((cut.stock_totals[0].total_length_mm - 1200.0).abs() < 1.0);

    let bom: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom")
            .result,
    )
    .expect("decode BomRow list");
    assert_eq!(
        bom.len(),
        1,
        "weld member with placed occurrences must emit one BOM row without duplicates: {bom:?}"
    );
    assert_eq!(bom[0].quantity, 4);
    assert_eq!(bom[0].profile.as_deref(), Some("SHS 40x40x3"));
}

#[test]
fn material_presets_use_accurate_densities_in_cut_list() {
    let w = Weldment::build("density_check", |w| {
        let bar = Profile::circle(10.0.mm());
        w.material(Material::BrushedAluminum);
        w.member("alu_bar", &bar, [0.0, 0.0, 0.0], [100.0, 0.0, 0.0]);
        let steel_bar = w.member("steel_bar", &bar, [0.0, 50.0, 0.0], [100.0, 50.0, 0.0]);
        w.set_material(&steel_bar, Material::KnurledSteel);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");

    let alu = cut
        .items
        .iter()
        .find(|i| i.material.as_deref() == Some("brushed_aluminum"))
        .expect("brushed_aluminum row");
    let steel = cut
        .items
        .iter()
        .find(|i| i.material.as_deref() == Some("knurled_steel"))
        .expect("knurled_steel row");
    // Volume = pi * 10^2 * 100 ≈ 31,415.9 mm^3 -> Alu ≈ 84.8 g, Steel ≈ 246.6 g
    assert!(
        (alu.mass_g - 84.8).abs() < 2.0,
        "brushed_aluminum must use 2.70 g/cm^3 density, got {}g",
        alu.mass_g
    );
    assert!(
        (steel.mass_g - 246.6).abs() < 3.0,
        "knurled_steel must use 7.85 g/cm^3 density, got {}g",
        steel.mass_g
    );
}

#[test]
fn gussets_with_different_included_angles_stay_separate_bom_rows() {
    let w = Weldment::build("gusset_angle_check", |w| {
        w.gusset(
            "g90",
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            50.0.mm(),
            50.0.mm(),
            6.0.mm(),
        );
        let a60 = 60.0_f64.to_radians();
        w.gusset(
            "g60",
            [100.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [a60.cos(), a60.sin(), 0.0],
            50.0.mm(),
            50.0.mm(),
            6.0.mm(),
        );
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let bom: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom")
            .result,
    )
    .expect("decode BomRow list");

    let gussets: Vec<_> = bom
        .iter()
        .filter(|r| r.profile.as_deref() == Some("GUSSET 50x50x6"))
        .collect();
    assert_eq!(
        gussets.len(),
        2,
        "90-deg and 60-deg GUSSET 50x50x6 must stay separate BOM rows: {gussets:?}"
    );
    assert_eq!(gussets[0].quantity, 1);
    assert_eq!(gussets[1].quantity, 1);
}

#[test]
fn resizing_two_ended_mitered_rail_preserves_both_miters() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 30.0..250.0)]
const TUBE_SIZE: f64 = 40.0;

pub fn two_ended_miter() -> Weldment {
    Weldment::build("two_ended_miter", |w| {
        let sq = Profile::square_tube(TUBE_SIZE.mm(), 5.0.mm(), 0.0.mm());
        let rail = w.member("rail", &sq, [0.0, 0.0, 0.0], [800.0, 0.0, 0.0]);
        let left = w.member("left", &sq, [0.0, 0.0, 0.0], [0.0, 600.0, 0.0]);
        let right = w.member("right", &sq, [800.0, 0.0, 0.0], [800.0, 600.0, 0.0]);
        w.trim(&rail, &left, JointKind::Miter);
        w.trim(&rail, &right, JointKind::Miter);
    })
}
"#;

    let mut doc = cadio_design::eval_rust_dsl(source)
        .expect("eval two_ended_miter")
        .document;
    doc.parameters
        .insert("TUBE_SIZE".to_owned(), "200".to_owned());
    doc.resolve_bindings().expect("resolve TUBE_SIZE=200");

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let session = program::replay(&registry, &doc).expect("replay resized two-ended miter");
    let cut = session.cut_list();

    let rail = cut
        .items
        .iter()
        .find(|i| (i.length_mm - 1000.0).abs() < 1.0)
        .expect("200mm rail mitered at both ends should have 800 + 2*100 = 1000mm cut length");
    assert_eq!(rail.profile, "SHS 200x200x5");
    assert!(
        rail.start_treatment.starts_with("miter(45.0deg")
            && rail.end_treatment.starts_with("miter(45.0deg"),
        "BOTH miters must be preserved after resize: {rail:?}"
    );
}

#[test]
fn suppressing_all_occurrences_of_weld_member_drops_quantity_to_zero() {
    let w = Weldment::build("suppressed_occ_check", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        w.member("rail", &sq, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
    });
    let (registry, mut session, ui) = replay_weldment(&w);

    let occ = registry
        .call(
            "doc.occurrence",
            json!({
                "definition": "suppressed_occ_check/rail",
                "x": 0.0,
                "y": 100.0,
                "z": 0.0,
                "quantity": 2
            }),
            &mut session,
            &ui,
        )
        .expect("place occurrence");
    let occ_id = occ.result["id"].as_str().expect("occ id").to_owned();

    registry
        .call(
            "doc.set_suppressed",
            json!({ "id": occ_id, "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress occurrence");

    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");
    assert!(
        cut.items.is_empty(),
        "suppressing all occurrences must drop weld member from cut_list: {cut:?}"
    );

    let bom: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom")
            .result,
    )
    .expect("decode BomRow list");
    assert!(
        bom.is_empty(),
        "suppressing all occurrences must drop weld member from BOM: {bom:?}"
    );
}

#[test]
fn placed_occurrence_reflects_subsequent_trim_member() {
    let w = Weldment::build("occ_trim_sync", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        w.member("rail", &sq, [0.0, 0.0, 0.0], [300.0, 0.0, 0.0]);
    });
    let (registry, mut session, ui) = replay_weldment(&w);

    let occ = registry
        .call(
            "doc.occurrence",
            json!({
                "definition": "occ_trim_sync/rail",
                "x": 0.0,
                "y": 100.0,
                "z": 0.0,
                "quantity": 1
            }),
            &mut session,
            &ui,
        )
        .expect("place occurrence");
    let occ_id = occ.result["id"].as_str().expect("occ id").to_owned();
    let vol_before = occ.result["volume"].as_f64().expect("occ vol before");

    registry
        .call(
            "doc.trim_member",
            json!({
                "member": "occ_trim_sync/rail",
                "kind": "butt",
                "plane_origin": [150.0, 0.0, 0.0],
                "plane_normal": [1.0, 0.0, 0.0],
                "keep_anchor": [250.0, 18.5, 0.0]
            }),
            &mut session,
            &ui,
        )
        .expect("trim rail in half");

    let occ_after = session
        .features()
        .iter()
        .find(|f| f.id == occ_id)
        .and_then(|f| f.body.as_ref())
        .map(|b| cadio_kernel::mass::volume(b))
        .expect("occ volume after trim");
    assert!(
        (occ_after - 0.5 * vol_before).abs() < 1e-3,
        "placed occurrence must update to trimmed geometry: before={vol_before}, after={occ_after}"
    );
}

#[test]
fn inch_document_converts_cut_list_length_to_mm_and_mass_to_grams() {
    let mut doc = cadio_model::Document::new(
        cadio_model::DocumentId::new("inch_frame").expect("valid doc id"),
        "inch_frame".to_owned(),
        cadio_model::Unit::Inch,
    );
    // 10 in long, 1 in radius solid bar:
    // length = 10 * 25.4 = 254.0 mm
    // volume = pi * 1^2 * 10 in^3 = 31.4159265 in^3 = 514,815.96 mm^3
    // mass (steel 7.85e-3 g/mm^3) ≈ 4041.3 g
    doc.push(cadio_model::Record::new(
        "inch_frame/bar",
        cadio_model::commands::WELD_MEMBER,
        json!({
            "profile_spec": "BAR D2in",
            "start": [0.0, 0.0, 0.0],
            "end": [10.0, 0.0, 0.0],
            "circle_radius": 1.0,
            "name": "bar"
        }),
    ));

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let session = program::replay(&registry, &doc).expect("replay inch weldment");
    let cut = session.cut_list();
    assert_eq!(cut.items.len(), 1);
    assert!(
        (cut.items[0].length_mm - 254.0).abs() < 0.2,
        "10 in member must report 254.0 mm, got {}",
        cut.items[0].length_mm
    );
    assert!(
        (cut.items[0].mass_g - 4041.3).abs() < 15.0,
        "10 in x R1 in steel bar must report ~4041.3 g, got {}",
        cut.items[0].mass_g
    );
}

#[test]
fn one_sided_miter_with_trim_both_false_preserves_target_length_on_replay() {
    let mut doc = cadio_model::Document::new(
        cadio_model::DocumentId::new("one_sided_miter").expect("valid doc id"),
        "one_sided_miter".to_owned(),
        cadio_model::Unit::Millimetre,
    );
    doc.push(
        cadio_model::Record::new(
            "one_sided_miter/a",
            cadio_model::commands::WELD_MEMBER,
            json!({
                "profile_spec": "SHS 40x40x3",
                "start": [0.0, 0.0, 0.0],
                "end": [300.0, 0.0, 0.0],
                "points": [[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]],
                "holes": [[[-17.0, -17.0], [-17.0, 17.0], [17.0, 17.0], [17.0, -17.0]]],
                "name": "a"
            }),
        )
        .at(cadio_model::SourceLocation::new("test.rs", 1)),
    );
    doc.push(
        cadio_model::Record::new(
            "one_sided_miter/b",
            cadio_model::commands::WELD_MEMBER,
            json!({
                "profile_spec": "SHS 40x40x3",
                "start": [0.0, 0.0, 0.0],
                "end": [0.0, 300.0, 0.0],
                "points": [[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]],
                "holes": [[[-17.0, -17.0], [-17.0, 17.0], [17.0, 17.0], [17.0, -17.0]]],
                "name": "b"
            }),
        )
        .at(cadio_model::SourceLocation::new("test.rs", 2)),
    );
    doc.push(cadio_model::Record::new(
        "one_sided_miter/trim#0",
        cadio_model::commands::TRIM_MEMBER,
        json!({
            "member": "one_sided_miter/a",
            "target": "one_sided_miter/b",
            "kind": "miter",
            "trim_both": false
        }),
    ));

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let session = program::replay(&registry, &doc).expect("replay one_sided_miter");
    let cut = session.cut_list();
    assert_eq!(
        cut.items.len(),
        2,
        "one-sided miter must leave untouched target b at 300mm square: {cut:?}"
    );
    let untouched = cut
        .items
        .iter()
        .find(|i| i.start_treatment == "square" && i.end_treatment == "square")
        .expect("untouched target b");
    assert!(
        (untouched.length_mm - 300.0).abs() < 0.2,
        "untouched target b must stay 300.0mm, got {}",
        untouched.length_mm
    );
}

#[test]
fn centered_and_laterally_offset_copes_stay_separate_cut_list_rows() {
    let w = Weldment::build("cope_offset_check", |w| {
        let main_tube = Profile::round_tube(40.0.mm(), 3.0.mm());
        let branch = Profile::round_tube(20.0.mm(), 2.0.mm());

        let post_centered = w.member(
            "post_centered",
            &main_tube,
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 200.0],
        );
        let br_centered = w.member(
            "br_centered",
            &branch,
            [0.0, 0.0, 100.0],
            [150.0, 0.0, 100.0],
        );
        w.trim(&br_centered, &post_centered, JointKind::Cope);

        let post_offset = w.member(
            "post_offset",
            &main_tube,
            [0.0, 205.0, 0.0],
            [0.0, 205.0, 200.0],
        );
        let br_offset = w.member(
            "br_offset",
            &branch,
            [0.0, 200.0, 100.0],
            [150.0, 200.0, 100.0],
        );
        w.trim(&br_offset, &post_offset, JointKind::Cope);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");

    let branches: Vec<_> = cut
        .items
        .iter()
        .filter(|i| i.profile == "CHS 20x2")
        .collect();
    assert_eq!(
        branches.len(),
        2,
        "centered vs laterally-offset copes must NOT merge: {branches:?}"
    );
    assert_eq!(branches[0].quantity, 1);
    assert_eq!(branches[1].quantity, 1);
}

#[test]
fn placed_primary_tube_is_respected_by_cope_and_trim() {
    let w = Weldment::build("placed_cope_check", |w| {
        let main_tube = Profile::round_tube(40.0.mm(), 3.0.mm());
        let branch = Profile::round_tube(20.0.mm(), 2.0.mm());

        // Place primary post at X=200 initially, then move it to X=0 via doc.place before coping.
        w.member("post", &main_tube, [200.0, 0.0, 0.0], [200.0, 0.0, 200.0]);
        w.member("branch", &branch, [0.0, 0.0, 100.0], [150.0, 0.0, 100.0]);
    });
    let (registry, mut session, ui) = replay_weldment(&w);

    registry
        .call(
            "doc.place",
            json!({ "id": "placed_cope_check/post", "x": -200.0, "y": 0.0, "z": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("move post to X=0 via doc.place");

    registry
        .call(
            "doc.cope_member",
            json!({
                "member": "placed_cope_check/branch",
                "target": "placed_cope_check/post"
            }),
            &mut session,
            &ui,
        )
        .expect("cope branch against placed post");

    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");

    let br = cut
        .items
        .iter()
        .find(|i| i.profile == "CHS 20x2")
        .expect("coped branch");
    // Post moved to X=0 with R=20mm, so branch [0..150] is coped back to ~130-132mm and has a Cope treatment.
    assert!(
        br.length_mm < 135.0,
        "branch must be coped at placed post X=0 (length < 135mm), got {}",
        br.length_mm
    );
    assert!(
        br.start_treatment.starts_with("cope(R20.0mm")
            || br.end_treatment.starts_with("cope(R20.0mm"),
        "branch must have cope(R20.0mm) treatment at placed post: {br:?}"
    );
}

#[test]
fn weldment_bom_rows_preserve_material_and_gusset_shape_in_definition() {
    let w = Weldment::build("bom_definition_keys", |w| {
        let sq = Profile::square_tube(40.0.mm(), 3.0.mm(), 0.0.mm());
        w.material(Material::BrushedAluminum);
        w.member("alu_bar", &sq, [0.0, 100.0, 0.0], [200.0, 100.0, 0.0]);
        let steel_bar = w.member("steel_bar", &sq, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        w.set_material(&steel_bar, Material::KnurledSteel);
        w.gusset(
            "g90",
            [0.0, 200.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            50.0.mm(),
            50.0.mm(),
            6.0.mm(),
        );
        let a60 = 60.0_f64.to_radians();
        w.gusset(
            "g60",
            [100.0, 200.0, 0.0],
            [1.0, 0.0, 0.0],
            [a60.cos(), a60.sin(), 0.0],
            50.0.mm(),
            50.0.mm(),
            6.0.mm(),
        );
    });

    let (registry, mut session, ui) = replay_weldment(&w);

    let bom: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom")
            .result,
    )
    .expect("decode BomRow list");

    let members: Vec<_> = bom
        .iter()
        .filter(|r| r.profile.as_deref() == Some("SHS 40x40x3"))
        .collect();
    assert_eq!(members.len(), 2, "expected 2 member BOM rows: {bom:?}");
    assert_ne!(
        members[0].definition, members[1].definition,
        "equal-length members with different materials must have distinct BomRow::definition keys: {members:?}"
    );

    let gussets: Vec<_> = bom
        .iter()
        .filter(|r| r.profile.as_deref() == Some("GUSSET 50x50x6"))
        .collect();
    assert_eq!(gussets.len(), 2, "expected 2 gusset BOM rows: {bom:?}");
    assert_ne!(
        gussets[0].definition, gussets[1].definition,
        "gussets with different angles must have distinct BomRow::definition keys: {gussets:?}"
    );
}

#[test]
fn plates_with_updated_thickness_param_split_into_separate_bom_rows() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 2.0..50.0)]
const T1: f64 = 6.0;
#[param(range = 2.0..50.0)]
const T2: f64 = 6.0;

pub fn build() -> Weldment {
    Weldment::build("plate_thick_split", |w| {
        w.base_plate(
            "p1",
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            80.0.mm(),
            80.0.mm(),
            T1.mm(),
        );
        w.base_plate(
            "p2",
            [200.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            80.0.mm(),
            80.0.mm(),
            T2.mm(),
        );
    })
}
"#;
    let mut doc = cadio_design::eval_rust_dsl(source)
        .expect("eval plate_thick_split")
        .document;
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = program::replay(&registry, &doc).expect("replay initial plates");
    let ui = UiSnapshot::default();
    let bom_before: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session, &ui)
            .expect("observe.bom before")
            .result,
    )
    .expect("decode bom before");
    assert_eq!(
        bom_before.len(),
        1,
        "identical 6mm plates merge: {bom_before:?}"
    );
    assert_eq!(bom_before[0].quantity, 2);

    doc.parameters.insert("T2".to_owned(), "10".to_owned());
    doc.resolve_bindings().expect("resolve T2=10");
    let mut session_after = program::replay(&registry, &doc).expect("replay updated plates");

    let bom_after: Vec<BomRow> = serde_json::from_value(
        registry
            .call("observe.bom", json!({}), &mut session_after, &ui)
            .expect("observe.bom after")
            .result,
    )
    .expect("decode bom after");
    assert_eq!(
        bom_after.len(),
        2,
        "plates with 6mm vs 10mm thickness must split into separate BOM rows: {bom_after:?}"
    );
    assert_ne!(bom_after[0].definition, bom_after[1].definition);
    assert!(
        bom_after
            .iter()
            .any(|r| r.profile.as_deref() == Some("PLATE 80x80x10")),
        "updated plate must report resolved 80x80x10 profile: {bom_after:?}"
    );
}

#[test]
fn placed_rotated_rect_tube_preserves_cross_section_orientation_on_trim() {
    let w = Weldment::build("placed_rot_rect", |w| {
        let rect = Profile::rect_tube(80.0.mm(), 20.0.mm(), 2.0.mm(), 0.0.mm());
        w.member("rail", &rect, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
        let post_sq = Profile::square_tube(20.0.mm(), 2.0.mm(), 0.0.mm());
        w.member("post", &post_sq, [-100.0, 150.0, 0.0], [100.0, 150.0, 0.0]);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    // Rotate rail 90 degrees about Z so its spine runs along +Y and its 80mm width lies along X.
    registry
        .call(
            "doc.place",
            json!({ "id": "placed_rot_rect/rail", "spin": 90.0 }),
            &mut session,
            &ui,
        )
        .expect("spin rail 90 deg");

    // Trim the +Y end with a plane tilted in X-Y (45 deg miter).
    registry
        .call(
            "doc.trim_member",
            json!({
                "member": "placed_rot_rect/rail",
                "target": "placed_rot_rect/post",
                "kind": "miter",
                "plane_origin": [0.0, 150.0, 0.0],
                "plane_normal": [-1.0, -1.0, 0.0]
            }),
            &mut session,
            &ui,
        )
        .expect("miter-trim placed rotated rect tube");

    let cut: CutListResult = serde_json::from_value(
        registry
            .call("observe.cut_list", json!({}), &mut session, &ui)
            .expect("observe.cut_list")
            .result,
    )
    .expect("decode CutListResult");

    let item = cut
        .items
        .iter()
        .find(|i| i.profile == "RHS 80x20x2")
        .expect("rotated RHS 80x20x2 item");
    // Because the 80mm width is along X (perpendicular to the +Y spine and tilted in the X-Y cut plane),
    // the 45-degree miter spans +/-40mm along Y around Y=150, so max Y = 190mm.
    assert!(
        (item.length_mm - 190.0).abs() < 1.5,
        "rotated 80x20 tube mitered across its 80mm width must measure ~190mm, got {}",
        item.length_mm
    );
}

#[test]
fn trim_and_cope_reject_occurrence_targets() {
    let w = Weldment::build("occ_reject", |w| {
        let chs = Profile::round_tube(20.0.mm(), 2.0.mm());
        w.member("post", &chs, [0.0, 0.0, -100.0], [0.0, 0.0, 100.0]);
        w.member("rail", &chs, [0.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
    });

    let (registry, mut session, ui) = replay_weldment(&w);
    let occ = registry
        .call(
            "doc.occurrence",
            json!({ "definition": "occ_reject/rail", "x": 0.0, "y": 100.0, "z": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("place occurrence");
    let occ_id = occ.result["id"].as_str().expect("occ id").to_owned();

    let trim_err = registry
        .call(
            "doc.trim_member",
            json!({
                "member": occ_id,
                "target": "occ_reject/post",
                "kind": "miter",
                "plane_origin": [100.0, 100.0, 0.0],
                "plane_normal": [-1.0, -1.0, 0.0]
            }),
            &mut session,
            &ui,
        )
        .expect_err("trim_member on an occurrence must be refused");
    assert!(
        matches!(trim_err, cadio_app::session::CommandError::Refused(_)),
        "expected Refused, got {trim_err:?}"
    );

    let cope_err = registry
        .call(
            "doc.cope_member",
            json!({
                "member": occ_id,
                "target": "occ_reject/post"
            }),
            &mut session,
            &ui,
        )
        .expect_err("cope_member on an occurrence must be refused");
    assert!(
        matches!(cope_err, cadio_app::session::CommandError::Refused(_)),
        "expected Refused, got {cope_err:?}"
    );
}
