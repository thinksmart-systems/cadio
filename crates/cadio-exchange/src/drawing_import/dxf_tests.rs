#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]

use cadio_model::Unit;
use cadio_model::drawing::AnnotationGeometry;

use super::import_dxf_drawing_str;

#[test]
fn dxf_type2_angular_uses_arc_point_16_26_to_select_quadrant_and_rejects_ambiguous_crossings() {
    // Line 1 crosses origin from (-20, 0) to (10, 0); Line 2 crosses origin at 60 deg from
    // (-10, -17.320508) to (5, 8.660254). Notice (-20, 0) and (-10, -17.32) are FARTHER from
    // origin than (10, 0) and (5, 8.66), so naive `farther` picks Quadrant III instead of I or II!
    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        // 1. Arc point (8, 3) in acute Quadrant I (+X, +60 deg ray): 60 deg, CCW start=(+10,0) -> end=(5,8.66).
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n-20.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n-10.0\n25\n-17.320508\n10\n5.0\n20\n8.660254\n16\n8.0\n26\n3.0\n",
        // 2. Arc point (-6, 5) in obtuse Quadrant II (-X, +60 deg ray): 120 deg, CCW start=(5,8.66) -> end=(-20,0).
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n-20.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n-10.0\n25\n-17.320508\n10\n5.0\n20\n8.660254\n16\n-6.0\n26\n5.0\n",
        // 3. Non-crossing segments on +X and +60 deg WITH 16/26 in Quadrant II (-5, 5): projects onto -X ray (120 deg).
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n2.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n1.0\n25\n1.732051\n10\n5.0\n20\n8.660254\n16\n-5.0\n26\n5.0\n",
        // 4. Arc point (5, 0) directly ON line 1 => degenerate quadrant, diagnosed unmapped.
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n-20.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n-10.0\n25\n-17.320508\n10\n5.0\n20\n8.660254\n16\n5.0\n26\n0.0\n",
        // 5. Crossing segments with NO 16/26 arc point => ambiguous quadrant, diagnosed unmapped.
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n-20.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n-10.0\n25\n-17.320508\n10\n5.0\n20\n8.660254\n",
        // 6. Non-crossing segments without 16/26 whose group 42 (120 deg) contradicts the 60 deg rays => unmapped.
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n2.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n1.0\n25\n1.732051\n10\n5.0\n20\n8.660254\n42\n2.0943951023931953\n",
        // 7. Non-crossing segments without 16/26 => unique rays (+10, 0) and (0, 10), 90 deg preserved.
        "0\nDIMENSION\n8\nDIM\n70\n2\n13\n2.0\n23\n0.0\n14\n10.0\n24\n0.0\n15\n0.0\n25\n2.0\n10\n0.0\n20\n10.0\n",
        "0\nENDSEC\n0\nEOF\n",
    );

    let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
        .expect("DXF with type-2 angular dimensions");
    assert_eq!(report.preserved_counts.get("DIMENSION"), Some(&4));
    assert_eq!(report.unmapped_entities.len(), 3);
    assert!(
        report
            .unmapped_entities
            .iter()
            .all(|u| u.entity_type == "DIMENSION")
    );

    let anns: Vec<_> = sheet.annotations.values().flatten().collect();
    assert_eq!(anns.len(), 4);

    // 1. Acute 60 deg in Quadrant I: CCW start along +X, end along +60 deg ray.
    match &anns[0].geometry {
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            value_radians,
            ..
        } => {
            let v1 = [start_mm[0] - vertex_mm[0], start_mm[1] - vertex_mm[1]];
            let v2 = [end_mm[0] - vertex_mm[0], end_mm[1] - vertex_mm[1]];
            assert!(v1[0] > 5.0 && v1[1].abs() < 1e-3);
            assert!(v2[0] > 2.0 && v2[1] > 5.0);
            assert!(v1[0] * v2[1] - v1[1] * v2[0] > 0.0, "must be CCW minor arc");
            assert!((value_radians.to_degrees() - 60.0).abs() < 1e-3);
        }
        other => panic!("expected Angular, got {other:?}"),
    }

    // 2. Obtuse 120 deg in Quadrant II: CCW start along +60 deg ray, end along -X.
    match &anns[1].geometry {
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            value_radians,
            ..
        } => {
            let v1 = [start_mm[0] - vertex_mm[0], start_mm[1] - vertex_mm[1]];
            let v2 = [end_mm[0] - vertex_mm[0], end_mm[1] - vertex_mm[1]];
            assert!(v1[0] > 2.0 && v1[1] > 5.0);
            assert!(v2[0] < -5.0 && v2[1].abs() < 1e-3);
            assert!(v1[0] * v2[1] - v1[1] * v2[0] > 0.0, "must be CCW minor arc");
            assert!((value_radians.to_degrees() - 120.0).abs() < 1e-3);
        }
        other => panic!("expected Angular, got {other:?}"),
    }

    // 3. Non-crossing segments with 16/26 in Quadrant II: projected onto -X ray for 120 deg CCW.
    match &anns[2].geometry {
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            value_radians,
            ..
        } => {
            let v1 = [start_mm[0] - vertex_mm[0], start_mm[1] - vertex_mm[1]];
            let v2 = [end_mm[0] - vertex_mm[0], end_mm[1] - vertex_mm[1]];
            assert!(v1[0] > 2.0 && v1[1] > 5.0);
            assert!(v2[0] < -5.0 && v2[1].abs() < 1e-3);
            assert!(v1[0] * v2[1] - v1[1] * v2[0] > 0.0, "must be CCW minor arc");
            assert!((value_radians.to_degrees() - 120.0).abs() < 1e-3);
        }
        other => panic!("expected Angular, got {other:?}"),
    }

    // 4. Non-crossing 90 deg preserved cleanly.
    match &anns[3].geometry {
        AnnotationGeometry::Angular { value_radians, .. } => {
            assert!((value_radians.to_degrees() - 90.0).abs() < 1e-3);
        }
        other => panic!("expected Angular, got {other:?}"),
    }
}

#[test]
fn dxf_type5_reflex_angular_dimensions_report_unmapped_instead_of_flipping_to_minor_arc() {
    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        // 1. Valid minor 90 deg arc with 10/20 inside Quadrant I.
        "0\nDIMENSION\n8\nDIM\n70\n5\n15\n0.0\n25\n0.0\n13\n20.0\n23\n0.0\n14\n0.0\n24\n20.0\n10\n10.0\n20\n10.0\n42\n1.5707963267948966\n",
        // 2. Reflex 270 deg arc indicated by 10/20 in Quadrant III (-10, -10) with omitted group 42.
        "0\nDIMENSION\n8\nDIM\n70\n5\n15\n0.0\n25\n0.0\n13\n20.0\n23\n0.0\n14\n0.0\n24\n20.0\n10\n-10.0\n20\n-10.0\n",
        // 3. Reflex 270 deg arc indicated by group 42 = 3*PI/2 (> PI) with omitted 10/20.
        "0\nDIMENSION\n8\nDIM\n70\n5\n15\n0.0\n25\n0.0\n13\n20.0\n23\n0.0\n14\n0.0\n24\n20.0\n42\n4.71238898038469\n",
        "0\nENDSEC\n0\nEOF\n",
    );

    let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
        .expect("DXF with minor and reflex type-5 angular dimensions");
    assert_eq!(report.preserved_counts.get("DIMENSION"), Some(&1));
    assert_eq!(sheet.annotations.values().flatten().count(), 1);
    assert_eq!(report.unmapped_entities.len(), 2);
    assert!(
        report
            .unmapped_entities
            .iter()
            .all(|u| u.entity_type == "DIMENSION")
    );
}

#[test]
fn dxf_leader_and_mleader_arrowheads_splines_and_hooklines_diagnose_unmapped() {
    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        // Preserved: LEADER with omitted 71, LEADER with explicit 71=0, plain straight MLEADER.
        "0\nLEADER\n8\nKEPT_CALLOUT\n10\n0.0\n20\n0.0\n10\n20.0\n20\n15.0\n",
        "0\nLEADER\n8\nKEPT_CALLOUT\n71\n0\n72\n0\n75\n0\n10\n0.0\n20\n20.0\n10\n20.0\n20\n35.0\n",
        "0\nMLEADER\n8\nKEPT_CALLOUT\n170\n1\n42\n0.0\n10\n30.0\n20\n0.0\n10\n45.0\n20\n15.0\n304\nCHAMFER 1X45\n",
        // Unmapped: LEADER with enabled arrowhead (71=1), spline (72=1), hookline (75=1).
        "0\nLEADER\n8\nARROW_LAYER\n71\n1\n10\n0.0\n20\n40.0\n10\n20.0\n20\n55.0\n",
        "0\nLEADER\n8\nSPLINE_LAYER\n71\n0\n72\n1\n10\n0.0\n20\n60.0\n10\n20.0\n20\n75.0\n",
        "0\nLEADER\n8\nHOOK_LAYER\n71\n0\n75\n1\n10\n0.0\n20\n80.0\n10\n20.0\n20\n95.0\n",
        // Unmapped: MLEADER with arrowhead size (42=2.5), spline type (170=2), inline formatting.
        "0\nMLEADER\n8\nMARROW_LAYER\n170\n1\n42\n2.5\n10\n30.0\n20\n40.0\n10\n45.0\n20\n55.0\n304\nARROWED\n",
        "0\nMLEADER\n8\nMSPLINE_LAYER\n170\n2\n10\n30.0\n20\n60.0\n10\n45.0\n20\n75.0\n304\nSPLINED\n",
        "0\nMLEADER\n8\nMFMT_LAYER\n170\n1\n10\n30.0\n20\n80.0\n10\n45.0\n20\n95.0\n304\n{\\H2x;BOLD}\n",
        "0\nENDSEC\n0\nEOF\n",
    );

    let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
        .expect("DXF contrasting plain vs arrowed/splined/hooked LEADER and MLEADER");
    let imp = sheet.imported.as_ref().expect("imported DXF");
    assert_eq!(imp.callouts.len(), 3);
    assert_eq!(report.preserved_counts.get("LEADER"), Some(&2));
    assert_eq!(report.preserved_counts.get("MLEADER"), Some(&1));
    for skipped_layer in [
        "ARROW_LAYER",
        "SPLINE_LAYER",
        "HOOK_LAYER",
        "MARROW_LAYER",
        "MSPLINE_LAYER",
        "MFMT_LAYER",
    ] {
        assert!(!imp.layers.contains_key(skipped_layer));
    }

    assert_eq!(report.unmapped_entities.len(), 6);
    assert!(report.unmapped_entities[0].reason.contains("group 71"));
    assert!(report.unmapped_entities[1].reason.contains("group 72"));
    assert!(report.unmapped_entities[2].reason.contains("group 75"));
    assert!(report.unmapped_entities[3].reason.contains("group 42"));
    assert!(report.unmapped_entities[4].reason.contains("group 170"));
    assert!(report.unmapped_entities[5].reason.contains("formatting"));
}
