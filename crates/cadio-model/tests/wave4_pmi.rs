#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests assert model contracts directly"
)]

use cadio_model::commands::{
    ADD_DATUM_FEATURE, ADD_FCF, AddDatumFeatureParams, AddFcfParams, DatumRefParam, IMPORT_DRAWING,
    ImportDrawingParams, ObservePmiValidateParams, validate_record,
};
use cadio_model::{
    DatumFeature, DatumGeometryKind, DatumRefEntry, DrawingImportError, DrawingImportReport,
    DrawingSheet, ImportedCallout, ImportedCurve2D, ImportedDimension, ImportedDrawingContent,
    ImportedDrawingEntity, ImportedDrawingFormat, ImportedLayer, ImportedTextNote,
    ImportedTitleBlock, LinetypeSemantic, MaterialCondition, PmiAnchor, PmiError, PmiModel,
    PmiStandard, SemanticFeatureControlFrame, SemanticGdtKind, SheetSize,
};
use serde_json::json;

#[test]
fn semantic_pmi_all_eight_characteristics_and_standards_roundtrip_deterministically() {
    let standards = [
        PmiStandard::Iso1101,
        PmiStandard::AsmeY14_5,
        PmiStandard::GbT1182,
    ];
    for std in standards {
        assert_eq!(PmiStandard::parse(std.as_str()), Some(std));
        assert_eq!(PmiStandard::parse(std.designation()), Some(std));
        assert!(!std.default_principle_note().is_empty());
    }

    let datums = vec![
        DatumFeature {
            id: "d_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("f1", 10),
            datum_kind: DatumGeometryKind::Plane,
        },
        DatumFeature {
            id: "d_b".to_owned(),
            label: 'B',
            anchor: PmiAnchor::named("f1", "bore_axis"),
            datum_kind: DatumGeometryKind::Axis,
        },
        DatumFeature {
            id: "d_c".to_owned(),
            label: 'C',
            anchor: PmiAnchor::face("f1", 12),
            datum_kind: DatumGeometryKind::CenterPlane,
        },
    ];
    for d in &datums {
        d.validate().expect("valid datum");
    }

    let frames = vec![
        SemanticFeatureControlFrame {
            id: "fcf_flat".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("f1", 10),
        },
        SemanticFeatureControlFrame {
            id: "fcf_para".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.08,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("f1", 11),
        },
        SemanticFeatureControlFrame {
            id: "fcf_perp".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Perpendicularity,
            diameter_zone: true,
            tolerance_mm: 0.04,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("f1", 20),
        },
        SemanticFeatureControlFrame {
            id: "fcf_conc".to_owned(),
            standard: PmiStandard::GbT1182,
            characteristic: SemanticGdtKind::Concentricity,
            diameter_zone: true,
            tolerance_mm: 0.03,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("f1", 21),
        },
        SemanticFeatureControlFrame {
            id: "fcf_pos".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.10,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![
                DatumRefEntry::new('A'),
                DatumRefEntry::with_modifier('B', MaterialCondition::Mmc),
                DatumRefEntry::with_modifier('C', MaterialCondition::Lmc),
            ],
            target: PmiAnchor::face("f1", 22),
        },
        SemanticFeatureControlFrame {
            id: "fcf_cyl".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Cylindricity,
            diameter_zone: false,
            tolerance_mm: 0.02,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("f1", 20),
        },
        SemanticFeatureControlFrame {
            id: "fcf_runout".to_owned(),
            standard: PmiStandard::GbT1182,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.06,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("f1", 21),
        },
        SemanticFeatureControlFrame {
            id: "fcf_prof".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::ProfileOfSurface {
                bilateral: false,
                unequal_outer_mm: Some(0.04),
            },
            diameter_zone: false,
            tolerance_mm: 0.12,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A'), DatumRefEntry::new('B')],
            target: PmiAnchor::face("f1", 30),
        },
    ];

    let model = PmiModel { datums, frames };
    model.validate().expect("full PMI model valid");
    for frame in &model.frames {
        frame
            .validate_semantic_rules()
            .expect("semantic rule valid");
        assert!(!frame.characteristic.symbol_utf8().is_empty());
        assert!(!frame.characteristic.ascii_tag().is_empty());
    }

    let json_a = serde_json::to_string(&model).expect("serialize a");
    let decoded: PmiModel = serde_json::from_str(&json_a).expect("deserialize");
    let json_b = serde_json::to_string(&decoded).expect("serialize b");
    assert_eq!(model, decoded);
    assert_eq!(json_a, json_b, "deterministic serde round-trip");
    assert!(model.frames[4].zone_label_utf8().contains('\u{00D8}'));
    assert!(model.frames[4].zone_label_utf8().contains('\u{24C2}'));
    assert!(model.frames[4].zone_label_ascii().contains("%%c0.10(M)"));
}

#[test]
fn semantic_pmi_upfront_refusals_catch_invalid_tolerance_datum_letters_and_duplicates() {
    let base = SemanticFeatureControlFrame {
        id: "fcf1".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Position,
        diameter_zone: true,
        tolerance_mm: 0.05,
        material_condition: MaterialCondition::Rfs,
        datum_frame: vec![DatumRefEntry::new('A')],
        target: PmiAnchor::face("f1", 1),
    };

    // Non-positive and non-finite tolerances.
    for bad_tol in [0.0, -0.01, f64::NAN, f64::INFINITY] {
        let mut f = base.clone();
        f.tolerance_mm = bad_tol;
        assert!(matches!(
            f.validate(),
            Err(PmiError::InvalidTolerance { .. })
        ));
    }

    // Invalid datum letter outside A..=Z.
    for bad_label in ['a', '1', ' ', '?'] {
        let mut f = base.clone();
        f.datum_frame = vec![DatumRefEntry::new(bad_label)];
        assert!(matches!(
            f.validate(),
            Err(PmiError::InvalidDatumLabel { label }) if label == bad_label
        ));

        let d = DatumFeature {
            id: "d1".to_owned(),
            label: bad_label,
            anchor: PmiAnchor::face("f1", 1),
            datum_kind: DatumGeometryKind::Plane,
        };
        assert!(matches!(
            d.validate(),
            Err(PmiError::InvalidDatumLabel { label }) if label == bad_label
        ));
    }

    // Duplicate datum reference inside one frame.
    let mut dup = base.clone();
    dup.datum_frame = vec![DatumRefEntry::new('A'), DatumRefEntry::new('A')];
    assert_eq!(
        dup.validate(),
        Err(PmiError::DuplicateDatumReference { label: 'A' })
    );

    // More than 3 datum references.
    let mut too_many = base.clone();
    too_many.datum_frame = vec![
        DatumRefEntry::new('A'),
        DatumRefEntry::new('B'),
        DatumRefEntry::new('C'),
        DatumRefEntry::new('D'),
    ];
    assert_eq!(
        too_many.validate(),
        Err(PmiError::TooManyDatums { count: 4 })
    );

    // Unequal outer profile zone exceeding total tolerance.
    let mut bad_unequal = base.clone();
    bad_unequal.characteristic = SemanticGdtKind::ProfileOfSurface {
        bilateral: false,
        unequal_outer_mm: Some(0.10),
    };
    assert!(matches!(
        bad_unequal.validate(),
        Err(PmiError::InvalidUnequalZone { .. })
    ));

    // Anchor with no target specifier.
    let mut bad_anchor = base;
    bad_anchor.target = PmiAnchor {
        body_id: "f1".to_owned(),
        face_id: None,
        anchor_id: None,
        selector: None,
    };
    assert!(matches!(
        bad_anchor.validate(),
        Err(PmiError::InvalidAnchor { .. })
    ));
}

#[test]
fn pmi_and_drawing_import_command_payloads_validate_and_roundtrip() {
    let datum_params = AddDatumFeatureParams {
        id: Some("dat_a".to_owned()),
        label: "A".to_owned(),
        body_id: "f1".to_owned(),
        face_id: Some(1),
        anchor_id: None,
        selector: None,
        datum_kind: DatumGeometryKind::Plane,
    };
    let datum_json = serde_json::to_value(&datum_params).unwrap();
    validate_record(ADD_DATUM_FEATURE, &datum_json).expect("valid datum record");

    let bad_datum = json!({
        "label": "AA",
        "body_id": "f1",
        "face_id": 1
    });
    assert!(validate_record(ADD_DATUM_FEATURE, &bad_datum).is_err());

    let fcf_params = AddFcfParams {
        id: Some("fcf_pos".to_owned()),
        standard: PmiStandard::AsmeY14_5,
        characteristic: SemanticGdtKind::Position,
        diameter_zone: true,
        tolerance_mm: 0.05,
        material_condition: MaterialCondition::Mmc,
        datum_frame: vec![DatumRefParam {
            label: "A".to_owned(),
            modifier: MaterialCondition::Rfs,
        }],
        body_id: "f1".to_owned(),
        face_id: Some(7),
        anchor_id: None,
        selector: None,
    };
    let fcf_json = serde_json::to_value(&fcf_params).unwrap();
    validate_record(ADD_FCF, &fcf_json).expect("valid fcf record");

    let bad_fcf = json!({
        "characteristic": { "kind": "flatness" },
        "tolerance_mm": -0.1,
        "body_id": "f1",
        "face_id": 1
    });
    assert!(validate_record(ADD_FCF, &bad_fcf).is_err());

    let obs = ObservePmiValidateParams {
        body_id: Some("f1".to_owned()),
    };
    obs.validate().expect("valid observe");
    assert!(
        ObservePmiValidateParams {
            body_id: Some("   ".to_owned())
        }
        .validate()
        .is_err()
    );

    let import_params = ImportDrawingParams {
        path: "/tmp/sample.dxf".to_owned(),
        sheet_name: Some("imported_1".to_owned()),
        chord_tolerance_mm: Some(0.05),
    };
    validate_record(
        IMPORT_DRAWING,
        &serde_json::to_value(&import_params).unwrap(),
    )
    .expect("valid import_drawing");
    assert!(
        validate_record(
            IMPORT_DRAWING,
            &json!({ "path": "", "chord_tolerance_mm": 0.05 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            IMPORT_DRAWING,
            &json!({ "path": "/tmp/a.dxf", "chord_tolerance_mm": 0.0 })
        )
        .is_err()
    );
}

#[test]
fn drawing_import_report_and_sheet_extension_roundtrip() {
    let mut tb = ImportedTitleBlock::default();
    tb.insert_tag("DWG_NO", "BRK-402".to_owned());
    tb.insert_tag("TITLE", "Mounting Bracket".to_owned());
    tb.insert_tag("REV", "C".to_owned());
    tb.insert_tag("SCALE", "1:1".to_owned());
    tb.insert_tag("AUTHOR", "A. Engineer".to_owned());
    tb.insert_tag("MATERIAL", "6061-T6".to_owned());
    tb.insert_tag("SHEET_SIZE", "A3".to_owned());
    tb.insert_tag("UNIT", "mm".to_owned());
    assert_eq!(tb.drawing_number.as_deref(), Some("BRK-402"));
    assert_eq!(tb.title.as_deref(), Some("Mounting Bracket"));
    assert_eq!(tb.revision.as_deref(), Some("C"));

    let mut content = ImportedDrawingContent {
        format: ImportedDrawingFormat::DxfR2010,
        source_version: "AC1024".to_owned(),
        title_block: tb,
        ..Default::default()
    };
    content.layers.insert(
        "VISIBLE".to_owned(),
        ImportedLayer {
            name: "VISIBLE".to_owned(),
            color_rgb: Some([0, 0, 0]),
            aci_color: Some(7),
            linetype_name: "CONTINUOUS".to_owned(),
            semantic: LinetypeSemantic::VisibleThick,
            visible: true,
            frozen: false,
        },
    );
    content.entities.push(ImportedDrawingEntity {
        layer: "VISIBLE".to_owned(),
        linetype: LinetypeSemantic::VisibleThick,
        curve: ImportedCurve2D::Line {
            start: [0.0, 0.0],
            end: [50.0, 0.0],
        },
        visible: true,
    });
    content.texts.push(ImportedTextNote {
        layer: "NOTES".to_owned(),
        position_mm: [10.0, 10.0],
        height_mm: 3.5,
        rotation_deg: 0.0,
        text_anchor: None,
        text: "BREAK EDGES".to_owned(),
        visible: true,
    });
    content.dimensions.push(ImportedDimension {
        layer: "DIMENSIONS".to_owned(),
        kind: "linear".to_owned(),
        text: "50.00".to_owned(),
        measurement_mm: Some(50.0),
        def_points_mm: vec![[0.0, 0.0], [50.0, 0.0]],
    });
    content.callouts.push(ImportedCallout {
        layer: "CALLOUT".to_owned(),
        vertices_mm: vec![[25.0, 0.0], [35.0, 10.0]],
        text: Some("DATUM A".to_owned()),
        visible: true,
    });

    let mut sheet = DrawingSheet::new(SheetSize::A3);
    sheet.imported = Some(content);
    sheet.validate().expect("imported sheet valid");

    let serialized = serde_json::to_string(&sheet).unwrap();
    let restored: DrawingSheet = serde_json::from_str(&serialized).unwrap();
    assert_eq!(sheet, restored);

    let mut report = DrawingImportReport {
        format: ImportedDrawingFormat::DxfR2010,
        source_version: "AC1024".to_owned(),
        source_unit: Some("mm".to_owned()),
        target_unit: "mm".to_owned(),
        layer_count: 1,
        ..Default::default()
    };
    report.record_preserved("LINE");
    report.record_approximated("SPLINE", 0.05);
    report.record_unmapped(
        "3DSOLID",
        "MODEL",
        "line:42",
        "3D B-Rep solid not supported in 2D sheet",
    );
    assert_eq!(report.total_preserved(), 1);
    assert_eq!(report.total_approximated(), 1);
    assert_eq!(report.unmapped_entities.len(), 1);

    let dwg_err = DrawingImportError::UnsupportedFormat("DWG".to_owned());
    assert!(dwg_err.to_string().contains("DWG"));
}

#[test]
fn format_pmi_number_preserves_sub_0001_tolerances_without_truncating_to_zero() {
    use cadio_model::format_pmi_number;

    assert_eq!(format_pmi_number(0.0), "0.00");
    assert_eq!(format_pmi_number(-0.0), "0.00");
    assert_eq!(format_pmi_number(0.05), "0.05");
    assert_eq!(format_pmi_number(0.1), "0.10");
    assert_eq!(format_pmi_number(1.0), "1.00");
    assert_eq!(format_pmi_number(0.1 + 0.2), "0.30");
    assert_eq!(format_pmi_number(0.00016), "0.00016");
    assert_eq!(format_pmi_number(0.00001), "0.00001");
    assert_eq!(format_pmi_number(0.00000025), "0.00000025");

    let fine_fcf = SemanticFeatureControlFrame {
        id: "f_fine".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Flatness,
        diameter_zone: false,
        tolerance_mm: 0.00016,
        material_condition: MaterialCondition::Rfs,
        datum_frame: Vec::new(),
        target: PmiAnchor::face("p", 1),
    };
    assert_eq!(fine_fcf.zone_label_utf8(), "0.00016");
    assert_eq!(fine_fcf.zone_label_ascii(), "0.00016");
}

#[test]
fn profile_of_surface_unilateral_zone_labels_render_standard_disposition() {
    let make = |standard: PmiStandard, bilateral: bool, unequal_outer_mm: Option<f64>| {
        SemanticFeatureControlFrame {
            id: "f_prof".to_owned(),
            standard,
            characteristic: SemanticGdtKind::ProfileOfSurface {
                bilateral,
                unequal_outer_mm,
            },
            diameter_zone: false,
            tolerance_mm: 0.10,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("p", 1),
        }
    };

    // Equal bilateral profile omits disposition suffix.
    let iso_bilat = make(PmiStandard::Iso1101, true, None);
    assert_eq!(iso_bilat.zone_label_utf8(), "0.10");
    assert_eq!(iso_bilat.zone_label_ascii(), "0.10");

    // Unilateral profile (`bilateral: false, unequal_outer_mm: None`) emits explicit 0 disposition.
    let iso_unilat = make(PmiStandard::Iso1101, false, None);
    assert_eq!(iso_unilat.zone_label_utf8(), "0.10 UZ 0");
    assert_eq!(iso_unilat.zone_label_ascii(), "0.10 UZ 0");
    assert_ne!(iso_unilat.zone_label_utf8(), iso_bilat.zone_label_utf8());

    let gb_unilat = make(PmiStandard::GbT1182, false, None);
    assert_eq!(gb_unilat.zone_label_utf8(), "0.10 UZ 0");
    assert_eq!(gb_unilat.zone_label_ascii(), "0.10 UZ 0");

    let asme_unilat = make(PmiStandard::AsmeY14_5, false, None);
    assert_eq!(asme_unilat.zone_label_utf8(), "0.10 \u{24CA} 0");
    assert_eq!(asme_unilat.zone_label_ascii(), "0.10 (U) 0");

    // Unequal bilateral/unilateral outer allowance keeps standard-specific marker and value.
    let asme_unequal = make(PmiStandard::AsmeY14_5, false, Some(0.04));
    assert_eq!(asme_unequal.zone_label_utf8(), "0.10 \u{24CA} 0.04");
    assert_eq!(asme_unequal.zone_label_ascii(), "0.10 (U) 0.04");

    let iso_unequal = make(PmiStandard::Iso1101, false, Some(0.04));
    assert_eq!(iso_unequal.zone_label_utf8(), "0.10 UZ 0.04");
    assert_eq!(iso_unequal.zone_label_ascii(), "0.10 UZ 0.04");
}
