#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "STEP AP242 PMI and 2D PMI rendering tests fail fast"
)]

use cadio_exchange::{
    LAYER_GDT, dxf_resolved_sheet_text_with_pmi, parse_step_with_imported_pmi,
    parse_step_with_semantic_pmi, parse_step_with_semantic_pmi_as,
    pdf_resolved_sheet_bytes_with_pmi, read_step_with_semantic_pmi, step_text_with_semantic_pmi,
    step_text_with_semantic_pmi_for_body, svg_resolved_sheet_with_pmi,
    write_step_with_semantic_pmi,
};
use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::Limit;
use cadio_kernel::extrude::extrude;
use cadio_kernel::hlr::{ProjectionView, ResolvedSheet, ResolvedView, TitleBlock, project_body};
use cadio_kernel::pmi::{PmiFrameStatus, PmiViolationKind, project_pmi_to_view, validate_pmi};
use cadio_model::{
    Axis, Body, DatumFeature, DatumGeometryKind, DatumRefEntry, EntityId, FaceSelector,
    MaterialCondition, PmiAnchor, PmiModel, PmiStandard, Profile, SemanticFeatureControlFrame,
    SemanticGdtKind, Sense, SurfaceDef, SurfaceKindFilter, Tolerance, Unit, Vector3,
};

fn build_holed_plate() -> Body {
    let plate = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("plate");
    cut_through_hole(&plate, Hole::at(0.0, 0.0, 5.0)).expect("holed plate")
}

fn find_face_by_normal(body: &Body, normal: Vector3) -> u64 {
    let unit = normal.normalized().unwrap();
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|face| {
            let Some(SurfaceDef::Plane { normal: fn_n, .. }) = body.surface(face.surface) else {
                return false;
            };
            let n = if face.sense == Sense::Reversed {
                *fn_n * -1.0
            } else {
                *fn_n
            };
            n.normalized().is_some_and(|v| v.dot(unit) > 0.999)
        })
        .map(|f| f.id.value())
        .expect("planar face")
}

fn find_cylindrical_face(body: &Body) -> u64 {
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|face| {
            matches!(
                body.surface(face.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .map(|f| f.id.value())
        .expect("cylindrical face")
}

fn full_eight_characteristic_pmi(body: &Body) -> PmiModel {
    let bot = find_face_by_normal(body, Vector3::new(0.0, 0.0, -1.0));
    let top = find_face_by_normal(body, Vector3::new(0.0, 0.0, 1.0));
    let side_x = find_face_by_normal(body, Vector3::new(1.0, 0.0, 0.0));
    let side_y = find_face_by_normal(body, Vector3::new(0.0, 1.0, 0.0));
    let bore = find_cylindrical_face(body);

    PmiModel {
        datums: vec![
            DatumFeature {
                id: "datum_a".to_owned(),
                label: 'A',
                anchor: PmiAnchor::face("plate", bot),
                datum_kind: DatumGeometryKind::Plane,
            },
            DatumFeature {
                id: "datum_b".to_owned(),
                label: 'B',
                anchor: PmiAnchor::face("plate", bore),
                datum_kind: DatumGeometryKind::Axis,
            },
            DatumFeature {
                id: "datum_c".to_owned(),
                label: 'C',
                anchor: PmiAnchor::face("plate", side_x),
                datum_kind: DatumGeometryKind::CenterPlane,
            },
        ],
        frames: vec![
            SemanticFeatureControlFrame {
                id: "fcf_flat".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Flatness,
                diameter_zone: false,
                tolerance_mm: 0.05,
                material_condition: MaterialCondition::Rfs,
                datum_frame: Vec::new(),
                target: PmiAnchor::face("plate", bot),
            },
            SemanticFeatureControlFrame {
                id: "fcf_para".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Parallelism,
                diameter_zone: false,
                tolerance_mm: 0.04,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('A')],
                target: PmiAnchor::face("plate", top),
            },
            SemanticFeatureControlFrame {
                id: "fcf_perp".to_owned(),
                standard: PmiStandard::AsmeY14_5,
                characteristic: SemanticGdtKind::Perpendicularity,
                diameter_zone: false,
                tolerance_mm: 0.06,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('A')],
                target: PmiAnchor::face("plate", side_y),
            },
            SemanticFeatureControlFrame {
                id: "fcf_conc".to_owned(),
                standard: PmiStandard::GbT1182,
                characteristic: SemanticGdtKind::Concentricity,
                diameter_zone: true,
                tolerance_mm: 0.03,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('B')],
                target: PmiAnchor::face("plate", bore),
            },
            SemanticFeatureControlFrame {
                id: "fcf_pos".to_owned(),
                standard: PmiStandard::AsmeY14_5,
                characteristic: SemanticGdtKind::Position,
                diameter_zone: true,
                tolerance_mm: 0.12,
                material_condition: MaterialCondition::Mmc,
                datum_frame: vec![
                    DatumRefEntry::new('A'),
                    DatumRefEntry::with_modifier('B', MaterialCondition::Mmc),
                    DatumRefEntry::with_modifier('C', MaterialCondition::Lmc),
                ],
                target: PmiAnchor::face("plate", bore),
            },
            SemanticFeatureControlFrame {
                id: "fcf_cyl".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Cylindricity,
                diameter_zone: false,
                tolerance_mm: 0.02,
                material_condition: MaterialCondition::Rfs,
                datum_frame: Vec::new(),
                target: PmiAnchor::face("plate", bore),
            },
            SemanticFeatureControlFrame {
                id: "fcf_runout_circ".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Runout { total: false },
                diameter_zone: false,
                tolerance_mm: 0.025,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('B')],
                target: PmiAnchor::face("plate", bore),
            },
            SemanticFeatureControlFrame {
                id: "fcf_runout_tot".to_owned(),
                standard: PmiStandard::GbT1182,
                characteristic: SemanticGdtKind::Runout { total: true },
                diameter_zone: false,
                tolerance_mm: 0.035,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('B')],
                target: PmiAnchor::face("plate", bore),
            },
            SemanticFeatureControlFrame {
                id: "fcf_profile".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::ProfileOfSurface {
                    bilateral: false,
                    unequal_outer_mm: Some(0.06),
                },
                diameter_zone: false,
                tolerance_mm: 0.15,
                material_condition: MaterialCondition::Lmc,
                datum_frame: vec![DatumRefEntry::new('A'), DatumRefEntry::new('C')],
                target: PmiAnchor::face("plate", bore),
            },
        ],
    }
}

#[test]
fn step_ap242_semantic_pmi_round_trips_all_eight_characteristics_losslessly() {
    let body = build_holed_plate();
    let pmi = full_eight_characteristic_pmi(&body);

    let step_1 = step_text_with_semantic_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("AP242 PMI export");
    let step_2 = step_text_with_semantic_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("repeat AP242 PMI export");
    assert_eq!(
        step_1, step_2,
        "STEP AP242 PMI emission must be bit-identical"
    );

    // Verify canonical ISO 10303-242 entity declarations are emitted.
    for entity in [
        "DATUM_FEATURE",
        "DATUM_SYSTEM",
        "DATUM_REFERENCE_COMPARTMENT",
        "FLATNESS_TOLERANCE",
        "PARALLELISM_TOLERANCE",
        "PERPENDICULARITY_TOLERANCE",
        "CONCENTRICITY_TOLERANCE",
        "POSITION_TOLERANCE",
        "CYLINDRICITY_TOLERANCE",
        "CIRCULAR_RUNOUT_TOLERANCE",
        "TOTAL_RUNOUT_TOLERANCE",
        "SURFACE_PROFILE_TOLERANCE",
        "GEOMETRIC_TOLERANCE_WITH_MODIFIERS",
        "MAXIMUM_MATERIAL_REQUIREMENT",
        "LEAST_MATERIAL_REQUIREMENT",
        "UNEQUALLY_DISPOSED_GEOMETRIC_TOLERANCE",
    ] {
        assert!(
            step_1.contains(entity),
            "AP242 STEP output missing expected entity `{entity}`"
        );
    }

    let (body_back, report, pmi_back) =
        parse_step_with_semantic_pmi(&step_1).expect("AP242 PMI parse");
    assert!(report.diagnostic.closed);
    assert_eq!(
        body_back.shells[0].faces.len(),
        body.shells[0].faces.len(),
        "B-Rep face count preserved"
    );

    assert_eq!(pmi_back.datums.len(), pmi.datums.len());
    for (orig, back) in pmi.datums.iter().zip(&pmi_back.datums) {
        assert_eq!(back.id, orig.id);
        assert_eq!(back.label, orig.label);
        assert_eq!(back.datum_kind, orig.datum_kind);
        assert_eq!(back.anchor.body_id, orig.anchor.body_id);
        assert!(back.anchor.face_id.is_some());
    }

    assert_eq!(pmi_back.frames.len(), pmi.frames.len());
    for (orig, back) in pmi.frames.iter().zip(&pmi_back.frames) {
        assert_eq!(back.id, orig.id);
        assert_eq!(back.standard, orig.standard);
        assert_eq!(back.diameter_zone, orig.diameter_zone);
        assert_eq!(back.material_condition, orig.material_condition);
        assert_eq!(back.datum_frame, orig.datum_frame);
        assert_eq!(back.target.body_id, orig.target.body_id);
        assert!(back.target.face_id.is_some());
        assert!(
            (back.tolerance_mm - orig.tolerance_mm).abs() < 1e-9,
            "tolerance mismatch for {}: {} vs {}",
            orig.id,
            back.tolerance_mm,
            orig.tolerance_mm
        );
        match (orig.characteristic, back.characteristic) {
            (
                SemanticGdtKind::ProfileOfSurface {
                    bilateral: ob,
                    unequal_outer_mm: ou,
                },
                SemanticGdtKind::ProfileOfSurface {
                    bilateral: bb,
                    unequal_outer_mm: bu,
                },
            ) => {
                assert_eq!(bb, ob);
                match (ou, bu) {
                    (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9),
                    (None, None) => {}
                    other => panic!("unequal_outer_mm mismatch: {other:?}"),
                }
            }
            (a, b) => assert_eq!(a, b),
        }
    }

    // Rebound face IDs on `body_back` must resolve cleanly: RFS directly measurable frames
    // validate as `Valid`, while `ProfileOfSurface` and MMC/LMC frames honestly report
    // `Unsupported` with their rebound target face IDs intact.
    let back_validation =
        validate_pmi(&[("plate", &body_back)], &pmi_back.datums, &pmi_back.frames);
    assert!(back_validation.datums.iter().all(|d| d.valid));
    for (frame, fe) in pmi_back.frames.iter().zip(&back_validation.frames) {
        assert!(
            fe.target_face_id.is_some(),
            "rebound AP242 target face ID must resolve for frame {}",
            fe.frame_id
        );
        let expect_unsupported =
            matches!(fe.characteristic, SemanticGdtKind::ProfileOfSurface { .. })
                || frame.material_condition != MaterialCondition::Rfs
                || frame
                    .datum_frame
                    .iter()
                    .any(|d| d.modifier != MaterialCondition::Rfs);
        if expect_unsupported {
            assert_eq!(fe.status, PmiFrameStatus::Unsupported, "{}", fe.frame_id);
            assert!(
                fe.violations
                    .iter()
                    .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
            );
        } else {
            assert_eq!(
                fe.status,
                PmiFrameStatus::Valid,
                "rebound AP242 frame {} must validate cleanly: {:?}",
                fe.frame_id,
                fe.violations
            );
        }
    }

    // Verify file I/O round-trip and unit-conversion readback.
    let tmp_dir = std::env::temp_dir().join(format!("cadio_ap242_pmi_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let step_path = tmp_dir.join("plate_pmi.step");
    write_step_with_semantic_pmi(&step_path, &body, Unit::Inch, Unit::Millimetre, &pmi)
        .expect("write AP242 file");
    let (_, _report, file_pmi) = read_step_with_semantic_pmi(&step_path).expect("read AP242 file");
    assert_eq!(file_pmi.frames.len(), pmi.frames.len());
    let (_, _, inch_pmi) =
        parse_step_with_semantic_pmi_as(&std::fs::read_to_string(&step_path).unwrap(), Unit::Inch)
            .expect("parse_as inch");
    assert!((inch_pmi.frames[4].tolerance_mm - 0.12).abs() < 1e-9);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn resolved_sheet_pmi_renders_deterministically_in_svg_pdf_and_dxf() {
    let body = build_holed_plate();
    let pmi = full_eight_characteristic_pmi(&body);

    let proj = project_body(&body, "plate", ProjectionView::Front, Tolerance::default());
    let view_pmi = project_pmi_to_view(
        "front",
        ProjectionView::Front,
        &[("plate", &body)],
        &pmi.datums,
        &pmi.frames,
    );
    assert_eq!(view_pmi.datums.len(), 3);
    assert_eq!(view_pmi.frames.len(), 9);

    let sheet = ResolvedSheet {
        size_mm: [297.0, 210.0],
        title_block: TitleBlock {
            title: "MBD PMI Test Sheet".to_owned(),
            part_number: "W4C-001".to_owned(),
            revision: "A".to_owned(),
            scale_label: "1:1".to_owned(),
            unit_label: "mm".to_owned(),
            ..TitleBlock::default()
        },
        views: vec![ResolvedView {
            name: "front".to_owned(),
            label: "FRONT".to_owned(),
            bounds_mm: (
                [proj.bounds_min[0] + 120.0, proj.bounds_min[1] + 100.0],
                [proj.bounds_max[0] + 120.0, proj.bounds_max[1] + 100.0],
            ),
            curves: Vec::new(),
            callouts: Vec::new(),
            annotations: Vec::new(),
        }],
    };
    let shifted_pmi = vec![view_pmi.transformed(1.0, [120.0, 100.0])];

    // SVG 1.1
    let svg_1 = svg_resolved_sheet_with_pmi(&sheet, &[], &shifted_pmi).expect("svg pmi");
    let svg_2 = svg_resolved_sheet_with_pmi(&sheet, &[], &shifted_pmi).expect("svg pmi repeat");
    assert_eq!(svg_1, svg_2, "SVG PMI output must be byte-identical");
    assert!(svg_1.contains("id=\"pmi-gdt\""));
    assert!(svg_1.contains("\u{2300}") || svg_1.contains("\u{00D8}"));
    assert!(svg_1.contains("0.12"));
    assert!(svg_1.contains(">A<"));
    assert!(svg_1.contains(">B<"));
    assert!(svg_1.contains(">C<"));

    // Vector PDF 1.4
    let pdf_1 = pdf_resolved_sheet_bytes_with_pmi(&sheet, &[], &shifted_pmi).expect("pdf pmi");
    let pdf_2 =
        pdf_resolved_sheet_bytes_with_pmi(&sheet, &[], &shifted_pmi).expect("pdf pmi repeat");
    assert_eq!(pdf_1, pdf_2, "PDF PMI output must be byte-identical");
    assert!(pdf_1.starts_with(b"%PDF-1.4\n"));
    let pdf_text = String::from_utf8_lossy(&pdf_1);
    assert!(pdf_text.trim_end().ends_with("%%EOF"));
    assert!(pdf_text.contains("0.12"));

    // DXF R12 LAYER_GDT
    let dxf_1 = dxf_resolved_sheet_text_with_pmi(&sheet, &shifted_pmi).expect("dxf pmi");
    let dxf_2 = dxf_resolved_sheet_text_with_pmi(&sheet, &shifted_pmi).expect("dxf pmi repeat");
    assert_eq!(dxf_1, dxf_2, "DXF PMI output must be byte-identical");
    assert!(
        dxf_1.is_ascii(),
        "DXF R12 PMI output must stay pure 7-bit ASCII"
    );
    assert!(dxf_1.contains(&format!("8\n{LAYER_GDT}\n")));
    assert!(dxf_1.contains("0.12"));
    assert!(dxf_1.contains("(M)"));
    assert!(dxf_1.contains("(L)"));
}

#[test]
fn step_ap242_semantic_pmi_preserves_selector_based_anchors_without_fabricating_face_ids() {
    let body = build_holed_plate();
    let compound_top = FaceSelector::And {
        selectors: vec![
            FaceSelector::Top,
            FaceSelector::CoordGt {
                axis: Axis::Z,
                value: 0.0,
            },
            FaceSelector::Not {
                selector: Box::new(FaceSelector::SurfaceKind {
                    surface: SurfaceKindFilter::Cylinder,
                }),
            },
        ],
    };

    let pmi = PmiModel {
        datums: vec![
            DatumFeature {
                id: "datum_a".to_owned(),
                label: 'A',
                anchor: PmiAnchor::selector("plate", FaceSelector::Bottom),
                datum_kind: DatumGeometryKind::Plane,
            },
            DatumFeature {
                id: "datum_b".to_owned(),
                label: 'B',
                anchor: PmiAnchor::selector(
                    "plate",
                    FaceSelector::SurfaceKind {
                        surface: SurfaceKindFilter::Cylinder,
                    },
                ),
                datum_kind: DatumGeometryKind::Axis,
            },
        ],
        frames: vec![
            SemanticFeatureControlFrame {
                id: "fcf_top_para".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Parallelism,
                diameter_zone: false,
                tolerance_mm: 0.05,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('A')],
                target: PmiAnchor::selector("plate", compound_top.clone()),
            },
            SemanticFeatureControlFrame {
                id: "fcf_bore_pos".to_owned(),
                standard: PmiStandard::AsmeY14_5,
                characteristic: SemanticGdtKind::Position,
                diameter_zone: true,
                tolerance_mm: 0.10,
                material_condition: MaterialCondition::Mmc,
                datum_frame: vec![
                    DatumRefEntry::new('A'),
                    DatumRefEntry::with_modifier('B', MaterialCondition::Mmc),
                ],
                target: PmiAnchor::selector(
                    "plate",
                    FaceSelector::SurfaceKind {
                        surface: SurfaceKindFilter::Cylinder,
                    },
                ),
            },
        ],
    };

    let step = step_text_with_semantic_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("AP242 export with selector anchors");
    let (body_back, _report, pmi_back) =
        parse_step_with_semantic_pmi(&step).expect("AP242 re-import with selector anchors");

    assert_eq!(pmi_back.datums.len(), pmi.datums.len());
    for (orig, back) in pmi.datums.iter().zip(&pmi_back.datums) {
        assert_eq!(back.anchor.body_id, orig.anchor.body_id);
        assert_eq!(back.anchor.face_id, None);
        assert_eq!(
            back.anchor.anchor_id, None,
            "selector-based datum anchor must not fabricate a fallback anchor_id"
        );
        assert_eq!(back.anchor.selector, orig.anchor.selector);
    }

    assert_eq!(pmi_back.frames.len(), pmi.frames.len());
    for (orig, back) in pmi.frames.iter().zip(&pmi_back.frames) {
        assert_eq!(back.target.body_id, orig.target.body_id);
        assert_eq!(back.target.face_id, None);
        assert_eq!(
            back.target.anchor_id, None,
            "selector-based frame anchor must not fabricate a fallback anchor_id"
        );
        assert_eq!(back.target.selector, orig.target.selector);
    }
    assert_eq!(pmi_back.frames[0].target.selector, Some(compound_top));

    // Re-imported selector-based anchors must resolve cleanly: RFS parallelism validates as
    // `Valid`, while MMC position honestly reports `Unsupported` with its resolved target face.
    let validation = validate_pmi(&[("plate", &body_back)], &pmi_back.datums, &pmi_back.frames);
    assert!(validation.datums.iter().all(|d| d.valid));
    assert_eq!(validation.frames[0].status, PmiFrameStatus::Valid);
    assert_eq!(validation.frames[1].status, PmiFrameStatus::Unsupported);
    assert!(validation.frames[1].target_face_id.is_some());
    assert!(
        validation.frames[1]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
}

#[test]
fn step_ap242_rebinds_noncontiguous_face_ids_to_imported_topology() {
    let mut body = build_holed_plate();
    // Simulate post-boolean / post-edit noncontiguous high face IDs.
    for (idx, face) in body.shells[0].faces.iter_mut().enumerate() {
        face.id = EntityId::new(1_000 + (idx as u64) * 37);
    }

    let bot_orig = find_face_by_normal(&body, Vector3::new(0.0, 0.0, -1.0));
    let top_orig = find_face_by_normal(&body, Vector3::new(0.0, 0.0, 1.0));
    let bore_orig = find_cylindrical_face(&body);
    assert!(bot_orig >= 1_000 && top_orig >= 1_000 && bore_orig >= 1_000);

    let pmi = PmiModel {
        datums: vec![
            DatumFeature {
                id: "datum_a".to_owned(),
                label: 'A',
                anchor: PmiAnchor::face("plate", bot_orig),
                datum_kind: DatumGeometryKind::Plane,
            },
            DatumFeature {
                id: "datum_b".to_owned(),
                label: 'B',
                anchor: PmiAnchor::face("plate", bore_orig),
                datum_kind: DatumGeometryKind::Axis,
            },
        ],
        frames: vec![
            SemanticFeatureControlFrame {
                id: "fcf_para".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Parallelism,
                diameter_zone: false,
                tolerance_mm: 0.05,
                material_condition: MaterialCondition::Rfs,
                datum_frame: vec![DatumRefEntry::new('A')],
                target: PmiAnchor::face("plate", top_orig),
            },
            SemanticFeatureControlFrame {
                id: "fcf_cyl".to_owned(),
                standard: PmiStandard::Iso1101,
                characteristic: SemanticGdtKind::Cylindricity,
                diameter_zone: false,
                tolerance_mm: 0.02,
                material_condition: MaterialCondition::Rfs,
                datum_frame: Vec::new(),
                target: PmiAnchor::face("plate", bore_orig),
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
                ],
                target: PmiAnchor::face("plate", bore_orig),
            },
        ],
    };

    let step = step_text_with_semantic_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("AP242 export with sparse face IDs");
    let (body_back, _report, pmi_back) =
        parse_step_with_semantic_pmi(&step).expect("AP242 import with sparse face IDs");

    let bot_rebuilt = find_face_by_normal(&body_back, Vector3::new(0.0, 0.0, -1.0));
    let top_rebuilt = find_face_by_normal(&body_back, Vector3::new(0.0, 0.0, 1.0));
    let bore_rebuilt = find_cylindrical_face(&body_back);
    assert_ne!(
        bot_rebuilt, bot_orig,
        "STEP import assigns fresh FaceIds distinct from sparse source IDs"
    );

    assert_eq!(pmi_back.datums[0].anchor.face_id, Some(bot_rebuilt));
    assert_eq!(pmi_back.datums[1].anchor.face_id, Some(bore_rebuilt));
    assert_eq!(pmi_back.frames[0].target.face_id, Some(top_rebuilt));
    assert_eq!(pmi_back.frames[1].target.face_id, Some(bore_rebuilt));
    assert_eq!(pmi_back.frames[2].target.face_id, Some(bore_rebuilt));

    let validation = validate_pmi(&[("plate", &body_back)], &pmi_back.datums, &pmi_back.frames);
    assert!(validation.datums.iter().all(|d| d.valid));
    assert_eq!(validation.frames[0].status, PmiFrameStatus::Valid);
    assert_eq!(validation.frames[1].status, PmiFrameStatus::Valid);
    assert_eq!(validation.frames[2].status, PmiFrameStatus::Unsupported);
    assert_eq!(validation.frames[2].target_face_id, Some(bore_rebuilt));
    assert!(
        validation.frames[2]
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::UnsupportedEvaluation)
    );
}

#[test]
fn step_ap242_rebinds_named_face_anchor_id_on_sparse_topology() {
    let mut body = build_holed_plate();
    for (idx, face) in body.shells[0].faces.iter_mut().enumerate() {
        face.id = EntityId::new(1_000 + (idx as u64) * 37);
    }
    let bot_orig = find_face_by_normal(&body, Vector3::new(0.0, 0.0, -1.0));
    let top_orig = find_face_by_normal(&body, Vector3::new(0.0, 0.0, 1.0));
    assert!(bot_orig >= 1_000 && top_orig >= 1_000);

    let pmi = PmiModel {
        datums: vec![DatumFeature {
            id: "datum_named".to_owned(),
            label: 'A',
            anchor: PmiAnchor::named("plate", format!("face:{bot_orig}")),
            datum_kind: DatumGeometryKind::Plane,
        }],
        frames: vec![SemanticFeatureControlFrame {
            id: "fcf_named".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::named("plate", format!("face:{top_orig}")),
        }],
    };

    let step = step_text_with_semantic_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("AP242 export with named face:<id> anchors");
    let (body_back, _report, pmi_back) =
        parse_step_with_semantic_pmi(&step).expect("AP242 import with named face:<id> anchors");

    let bot_rebuilt = find_face_by_normal(&body_back, Vector3::new(0.0, 0.0, -1.0));
    let top_rebuilt = find_face_by_normal(&body_back, Vector3::new(0.0, 0.0, 1.0));
    assert_ne!(bot_rebuilt, bot_orig);
    assert_ne!(top_rebuilt, top_orig);

    assert_eq!(pmi_back.datums[0].anchor.face_id, None);
    assert_eq!(
        pmi_back.datums[0].anchor.anchor_id.as_deref(),
        Some(format!("face:{bot_rebuilt}").as_str())
    );
    assert_eq!(pmi_back.frames[0].target.face_id, None);
    assert_eq!(
        pmi_back.frames[0].target.anchor_id.as_deref(),
        Some(format!("face:{top_rebuilt}").as_str())
    );

    let validation = validate_pmi(&[("plate", &body_back)], &pmi_back.datums, &pmi_back.frames);
    assert!(
        validation.valid,
        "rebound named face:<id> PMI anchors must validate cleanly: {:?}",
        validation.violations
    );
}

#[test]
fn step_ap242_scopes_face_ordinal_rebinding_strictly_to_exported_body() {
    // Deliberate numeric face-ID collision: Body A has datum A on face ID 107, and exported
    // Body B ALSO has a face numbered 107 (plus its own target face 205). Exporting Body B
    // must rebind ONLY Body B's anchors and must NEVER emit Body B's face_ord for Body A's datum.
    let mut body_b = build_holed_plate();
    for (idx, face) in body_b.shells[0].faces.iter_mut().enumerate() {
        face.id = EntityId::new(107 + (idx as u64) * 98);
    }
    let colliding_b_id = body_b.shells[0].faces[0].id.value();
    assert_eq!(colliding_b_id, 107);
    let b_top_orig = find_face_by_normal(&body_b, Vector3::new(0.0, 0.0, 1.0));
    assert_ne!(b_top_orig, 107);

    let pmi = PmiModel {
        datums: vec![DatumFeature {
            id: "datum_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("body_a", 107),
            datum_kind: DatumGeometryKind::Plane,
        }],
        frames: vec![SemanticFeatureControlFrame {
            id: "fcf_b_para".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("body_b", b_top_orig),
        }],
    };

    let step = step_text_with_semantic_pmi_for_body(
        &body_b,
        "body_b",
        Unit::Millimetre,
        Unit::Millimetre,
        &pmi,
    )
    .expect("scoped single-body AP242 export");

    // Verify STEP encoding marks body_a's datum external without any face_ord from body_b.
    let datum_line = step
        .lines()
        .find(|line| line.contains("DATUM_FEATURE("))
        .expect("DATUM_FEATURE line");
    assert!(
        datum_line.contains("body=body_a;face=107;external=1"),
        "cross-body datum must carry external=1 without body_b's face_ord: {datum_line}"
    );
    assert!(
        !datum_line.contains("face_ord="),
        "cross-body datum must not carry body_b's face_ord: {datum_line}"
    );

    let (body_back, _report, mut imported) =
        parse_step_with_imported_pmi(&step).expect("import scoped AP242 STEP");
    let b_top_rebuilt = find_face_by_normal(&body_back, Vector3::new(0.0, 0.0, 1.0));

    // Local frame rebinds to body_b's reconstructed face ID; external datum keeps body_a & face 107.
    assert_eq!(imported.pmi.frames[0].target.face_id, Some(b_top_rebuilt));
    assert!(imported.external_frame_ids.is_empty());
    assert_eq!(imported.pmi.datums[0].anchor.body_id, "body_a");
    assert_eq!(imported.pmi.datums[0].anchor.face_id, Some(107));
    assert!(imported.external_datum_ids.contains("datum_a"));

    // Session rebinding to a newly assigned imported feature ID rebinds ONLY local anchors and
    // isolates all external anchors into `external:` so they never bind onto unrelated bodies.
    imported.rebind_local_body("feature_9");
    assert_eq!(imported.pmi.frames[0].target.body_id, "feature_9");
    assert_eq!(imported.pmi.frames[0].target.face_id, Some(b_top_rebuilt));
    assert_eq!(imported.pmi.datums[0].anchor.body_id, "external:body_a");
    assert_eq!(imported.pmi.datums[0].anchor.face_id, Some(107));

    // Rebinding again is idempotent (never double-prefixes `external:`).
    imported.rebind_local_body("body_a");
    assert_eq!(imported.pmi.frames[0].target.body_id, "body_a");
    assert_eq!(imported.pmi.datums[0].anchor.body_id, "external:body_a");
    assert_eq!(imported.pmi.datums[0].anchor.face_id, Some(107));
}

#[test]
fn step_ap242_scales_coord_selector_thresholds_across_inch_and_millimetre_units() {
    // 2-inch tall block (z in [-1.0, +1.0] inches, i.e. [-25.4, +25.4] mm) with coordinate-
    // threshold FaceSelectors expressed in inches: Top & CoordLt(Z, 1.5), Bottom & CoordGt(Z, -1.5).
    let inch_body = extrude(
        &Profile::rectangle(4.0, 3.0),
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("inch block");
    let top_sel = FaceSelector::And {
        selectors: vec![
            FaceSelector::Top,
            FaceSelector::CoordLt {
                axis: Axis::Z,
                value: 1.5,
            },
        ],
    };
    let bot_sel = FaceSelector::And {
        selectors: vec![
            FaceSelector::Bottom,
            FaceSelector::CoordGt {
                axis: Axis::Z,
                value: -1.5,
            },
        ],
    };
    let pmi = PmiModel {
        datums: vec![DatumFeature {
            id: "d_bot".to_owned(),
            label: 'A',
            anchor: PmiAnchor::selector("block", bot_sel),
            datum_kind: DatumGeometryKind::Plane,
        }],
        frames: vec![SemanticFeatureControlFrame {
            id: "f_para".to_owned(),
            standard: PmiStandard::AsmeY14_5,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::selector("block", top_sel),
        }],
    };

    // Export inch document to millimetre STEP AP242.
    let step_mm = step_text_with_semantic_pmi(&inch_body, Unit::Inch, Unit::Millimetre, &pmi)
        .expect("export inch block to mm STEP AP242");

    // 1. Re-import as Millimetre: thresholds must be scaled by 25.4 (38.1 / -38.1 mm) and match.
    let (mm_body, mm_report, mm_pmi) =
        parse_step_with_semantic_pmi_as(&step_mm, Unit::Millimetre).expect("import as millimetre");
    assert_eq!(mm_report.unit, Unit::Millimetre);
    match mm_pmi.frames[0].target.selector.as_ref() {
        Some(FaceSelector::And { selectors }) => match &selectors[1] {
            FaceSelector::CoordLt {
                axis: Axis::Z,
                value,
            } => {
                assert!(
                    (value - 38.1).abs() < 1e-9,
                    "expected 1.5 in -> 38.1 mm, got {value}"
                );
            }
            other => panic!("expected CoordLt(Z), got {other:?}"),
        },
        other => panic!("expected And selector, got {other:?}"),
    }
    let mm_val = validate_pmi(&[("block", &mm_body)], &mm_pmi.datums, &mm_pmi.frames);
    assert!(
        mm_val.valid,
        "mm-imported CoordLt/CoordGt selectors must resolve and validate cleanly: {:?}",
        mm_val.violations
    );

    // 2. Re-import preserving document unit (Inch): thresholds must round-trip back to 1.5 / -1.5 in.
    let (in_body, in_report, in_pmi) =
        parse_step_with_semantic_pmi(&step_mm).expect("import preserving inch unit");
    assert_eq!(in_report.unit, Unit::Inch);
    match in_pmi.frames[0].target.selector.as_ref() {
        Some(FaceSelector::And { selectors }) => match &selectors[1] {
            FaceSelector::CoordLt {
                axis: Axis::Z,
                value,
            } => {
                assert!(
                    (value - 1.5).abs() < 1e-9,
                    "expected 38.1 mm -> 1.5 in, got {value}"
                );
            }
            other => panic!("expected CoordLt(Z), got {other:?}"),
        },
        other => panic!("expected And selector, got {other:?}"),
    }
    let in_val = validate_pmi(&[("block", &in_body)], &in_pmi.datums, &in_pmi.frames);
    assert!(
        in_val.valid,
        "inch-reimported CoordLt/CoordGt selectors must resolve and validate cleanly: {:?}",
        in_val.violations
    );
}

#[test]
fn step_ap242_unassociated_external_pmi_stays_dangling_not_bound_to_face_zero() {
    let body = build_holed_plate();
    let bot = find_face_by_normal(&body, Vector3::new(0.0, 0.0, -1.0));
    let top = find_face_by_normal(&body, Vector3::new(0.0, 0.0, 1.0));
    let pmi = PmiModel {
        datums: vec![DatumFeature {
            id: "d_ext".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("plate", bot),
            datum_kind: DatumGeometryKind::Plane,
        }],
        frames: vec![SemanticFeatureControlFrame {
            id: "f_flat".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: PmiAnchor::face("plate", top),
        }],
    };
    let raw_step = step_text_with_semantic_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("export base AP242 STEP");

    // Simulate an external STEP AP242 file whose DATUM_FEATURE/DATUM descriptions and
    // SHAPE_ASPECT name carry no Cadio face association (empty strings instead of `body=...`).
    let unassociated_step: String = raw_step
        .lines()
        .map(|line| {
            if let Some(eq) = line.find("=DATUM_FEATURE(") {
                let prefix = &line[..eq];
                let tail = line.rsplit_once(",#").map(|(_, t)| t).unwrap_or("");
                format!("{prefix}=DATUM_FEATURE('d_ext','',#{tail}")
            } else if let Some(eq) = line.find("=DATUM(") {
                let prefix = &line[..eq];
                let tail = line.rsplit_once(",#").map(|(_, t)| t).unwrap_or("");
                format!("{prefix}=DATUM('d_ext','',#{tail}")
            } else if let Some(eq) = line.find("=SHAPE_ASPECT(") {
                let prefix = &line[..eq];
                let tail = line.rsplit_once(",#").map(|(_, t)| t).unwrap_or("");
                format!("{prefix}=SHAPE_ASPECT('','',#{tail}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let (body_back, _rep, pmi_back) =
        parse_step_with_semantic_pmi(&unassociated_step).expect("parse unassociated AP242 STEP");
    assert_eq!(pmi_back.datums.len(), 1);
    assert_eq!(pmi_back.frames.len(), 1);
    assert_eq!(pmi_back.datums[0].anchor.face_id, None);
    assert_eq!(
        pmi_back.datums[0].anchor.anchor_id.as_deref(),
        Some("unassociated")
    );
    assert_eq!(pmi_back.frames[0].target.face_id, None);
    assert_eq!(
        pmi_back.frames[0].target.anchor_id.as_deref(),
        Some("unassociated")
    );

    let report = validate_pmi(
        &[(&pmi_back.frames[0].target.body_id, &body_back)],
        &pmi_back.datums,
        &pmi_back.frames,
    );
    assert!(
        !report.valid,
        "unassociated external STEP PMI must not silently bind to face:0 and validate"
    );
    assert_eq!(report.frames[0].status, PmiFrameStatus::Invalid);
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.kind == PmiViolationKind::DanglingAnchor),
        "expected DanglingAnchor violation for unassociated STEP PMI, got {:?}",
        report.violations
    );
}
