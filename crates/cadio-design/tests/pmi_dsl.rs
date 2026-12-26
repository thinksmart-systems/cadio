#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "cadio-design PMI DSL tests fail fast"
)]

use cadio_design::prelude::*;
use cadio_design::{Manifest, SurfaceKindFilter, emit, eval_rust_dsl, lift_document};
use cadio_model::commands::{ADD_DATUM_FEATURE, ADD_FCF, AddFcfParams};

#[test]
fn pmi_rust_dsl_lowers_lifts_losslessly_and_re_evaluates_identically() {
    let part = Part::new("bracket")
        .box_("plate", 40.0.mm(), 30.0.mm(), 5.0.mm(), 5.0.mm())
        .cut_hole("bore", "plate", 5.0.mm())
        .datum_feature(
            "datum_a",
            Datum::plane('A').on_faces("plate", faces().bottom()),
        )
        .datum_feature(
            "datum_b",
            Datum::axis('B').on_faces("plate", faces().surface_kind(SurfaceKindFilter::Cylinder)),
        )
        .datum_feature(
            "datum_c",
            Datum::center_plane('C').on_anchor("plate", "right"),
        )
        .feature_control_frame(
            "fcf_flat",
            Fcf::flatness(0.05.mm()).on_faces("plate", faces().bottom()),
        )
        .feature_control_frame(
            "fcf_pos",
            Fcf::position(0.12.mm())
                .standard(PmiStandard::AsmeY14_5)
                .diameter_zone()
                .mmc()
                .datum('A')
                .datum_mmc('B')
                .datum_lmc('C')
                .on_faces("plate", faces().surface_kind(SurfaceKindFilter::Cylinder)),
        )
        .feature_control_frame(
            "fcf_runout",
            Fcf::total_runout(0.03.mm())
                .standard(PmiStandard::GbT1182)
                .datum('B')
                .on_face("plate", 7),
        )
        .feature_control_frame(
            "fcf_profile",
            Fcf::profile_of_surface(0.10.mm())
                .unequal_outer(0.04.mm())
                .datum('A')
                .on_faces("plate", faces().top()),
        );

    // Part body evaluation skips PMI metadata cleanly and builds the solid.
    let build = part.body_with(None).expect("part builds with PMI attached");
    assert!(!build.body.shells.is_empty());

    let manifest = Manifest::parse("[project]\nname = \"bracket\"\nunits = \"mm\"\n").unwrap();
    let doc = emit(&[part], &manifest);
    let datum_records = doc
        .program
        .iter()
        .filter(|r| r.command == ADD_DATUM_FEATURE)
        .count();
    let fcf_records = doc.program.iter().filter(|r| r.command == ADD_FCF).count();
    assert_eq!(datum_records, 3);
    assert_eq!(fcf_records, 4);

    // Lossless lift into idiomatic Rust DSL.
    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "PMI document must lift with zero unlifted records, got: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains(".datum_feature("));
    assert!(lifted.source.contains(".feature_control_frame("));
    assert!(lifted.source.contains("PmiStandard::AsmeY14_5"));
    assert!(lifted.source.contains("PmiStandard::GbT1182"));

    // Re-evaluate lifted Rust DSL and verify exact program parity.
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted PMI DSL");
    assert_eq!(re_eval.document.program.len(), doc.program.len());
    for (orig, re) in doc.program.iter().zip(&re_eval.document.program) {
        assert_eq!(re.id, orig.id);
        assert_eq!(re.command, orig.command);
        assert_eq!(re.params, orig.params);
    }

    // Verify FCF tolerance field is tracked in AstBindingMap.
    let pos_idx = re_eval
        .document
        .program
        .iter()
        .position(|r| r.id.ends_with("/fcf_pos"))
        .unwrap();
    assert!(
        re_eval.binding(pos_idx, "tolerance_mm").is_some(),
        "FCF tolerance_mm should have AST ownership tracking"
    );
    let parsed_pos: AddFcfParams =
        serde_json::from_value(re_eval.document.program[pos_idx].params.clone()).unwrap();
    assert_eq!(parsed_pos.standard, PmiStandard::AsmeY14_5);
    assert!(parsed_pos.diameter_zone);
    assert_eq!(parsed_pos.material_condition, MaterialCondition::Mmc);
    assert_eq!(parsed_pos.datum_frame.len(), 3);
}

#[test]
fn pmi_dsl_refuses_invalid_semantic_gdt_before_lowering() {
    // 1. Flatness with datum reference -> refused upfront with named feature & param.
    let err = Part::new("p")
        .box_("b", 20.0.mm(), 20.0.mm(), 5.0.mm(), 5.0.mm())
        .try_feature_control_frame(
            "bad_flat",
            Fcf::flatness(0.05.mm()).datum('A').on_face("b", 1),
        )
        .expect_err("flatness with datum must fail upfront");
    assert_eq!(err.feature, "bad_flat");
    assert_eq!(err.param, "datum_frame");

    // 2. Cylindricity with MMC modifier -> refused upfront.
    let err = Part::new("p")
        .box_("b", 20.0.mm(), 20.0.mm(), 5.0.mm(), 5.0.mm())
        .try_feature_control_frame(
            "bad_cyl",
            Fcf::cylindricity(0.05.mm()).mmc().on_face("b", 1),
        )
        .expect_err("cylindricity with MMC must fail upfront");
    assert_eq!(err.feature, "bad_cyl");
    assert_eq!(err.param, "material_condition");

    // 3. Position without datum -> refused upfront.
    let err = Part::new("p")
        .box_("b", 20.0.mm(), 20.0.mm(), 5.0.mm(), 5.0.mm())
        .try_feature_control_frame("bad_pos", Fcf::position(0.05.mm()).on_face("b", 1))
        .expect_err("position without datum must fail upfront");
    assert_eq!(err.feature, "bad_pos");
    assert_eq!(err.param, "datum_frame");

    // 4. Negative tolerance -> refused upfront.
    let err = Part::new("p")
        .box_("b", 20.0.mm(), 20.0.mm(), 5.0.mm(), 5.0.mm())
        .try_feature_control_frame("bad_tol", Fcf::flatness(-0.01.mm()).on_face("b", 1))
        .expect_err("negative tolerance must fail upfront");
    assert_eq!(err.feature, "bad_tol");
    assert_eq!(err.param, "tolerance_mm");

    // 5. eval_rust_dsl refuses invalid semantic PMI cleanly without panicking.
    let bad_src = r#"
use cadio_design::prelude::*;
pub fn plate() -> Part {
    Part::new("plate")
        .box_("b", 20.0.mm(), 20.0.mm(), 5.0.mm(), 5.0.mm())
        .feature_control_frame("bad", Fcf::flatness(0.05.mm()).datum('A').on_face("b", 1))
}
"#;
    let eval_err = eval_rust_dsl(bad_src).expect_err("eval_rust_dsl must refuse flatness+datum");
    assert!(
        eval_err.message.contains("forbids datum"),
        "unexpected error: {}",
        eval_err.message
    );
}
