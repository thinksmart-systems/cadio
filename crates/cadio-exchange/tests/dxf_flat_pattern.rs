use cadio_exchange::dxf::{
    DxfEntity, LAYER_BEND_DOWN, LAYER_BEND_UP, LAYER_DIMENSIONS, LAYER_OUTER_CUT, LAYER_RELIEF_CUT,
    dxf_flat_pattern_text, read_dxf_str, write_dxf_flat_pattern,
};
use cadio_kernel::sheet_metal::{FlatSegment, bend_deduction, unfold_flat_pattern};
use cadio_model::Unit;
use cadio_model::sheet_metal::{
    BendDirection, BendSpec, CornerReliefKind, CornerReliefSpec, SheetMetalModel,
};

fn z_bracket_with_relief() -> SheetMetalModel {
    let mut model = SheetMetalModel::new_rectangle(100.0, 50.0, 2.0);
    model.default_k_factor = 0.40;
    model.default_inside_radius_mm = 3.0;
    model.bends.push(BendSpec {
        id: "b1".to_owned(),
        parent_flange: "base".to_owned(),
        edge_selector: "pos_x".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 3.0,
        flange_length_mm: 40.0,
        k_factor: 0.40,
        direction: BendDirection::Up,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: Some(CornerReliefSpec::new(CornerReliefKind::Obround, 2.5, 4.0)),
    });
    model.bends.push(BendSpec {
        id: "b2".to_owned(),
        parent_flange: "b1".to_owned(),
        edge_selector: "outer".to_owned(),
        angle_deg: 90.0,
        inside_radius_mm: 3.0,
        flange_length_mm: 30.0,
        k_factor: 0.40,
        direction: BendDirection::Down,
        start_offset_mm: 0.0,
        end_offset_mm: 0.0,
        relief: None,
    });
    model
}

#[test]
fn z_bracket_dxf_r12_emits_all_five_layers_7bit_ascii_and_exact_span() {
    let model = z_bracket_with_relief();
    let flat = unfold_flat_pattern(&model).expect("unfold Z-bracket");
    let text = dxf_flat_pattern_text(&flat, Unit::Millimetre).expect("render DXF R12");

    // 1. Strict 7-bit ASCII and DXF R12 AC1009 header.
    assert!(text.is_ascii(), "DXF R12 flat pattern must be 7-bit ASCII");
    assert!(text.contains("AC1009"), "DXF must declare AC1009 version");

    // 2. Parse back with cadio-exchange's own DXF reader and verify every layer!
    let parsed = read_dxf_str(&text).expect("parse written flat-pattern DXF");
    assert_eq!(parsed.acad_version, "AC1009");
    assert_eq!(parsed.unit, Some(Unit::Millimetre));

    let layer_names: Vec<&str> = parsed.layers.iter().map(|l| l.name.as_str()).collect();
    for expected in [
        LAYER_OUTER_CUT,
        LAYER_RELIEF_CUT,
        LAYER_BEND_UP,
        LAYER_BEND_DOWN,
        LAYER_DIMENSIONS,
    ] {
        assert!(
            layer_names.contains(&expected),
            "LAYER table missing `{expected}`: {layer_names:?}"
        );
        assert!(
            parsed.entities.iter().any(|e| e.layer() == expected),
            "ENTITIES section missing entities on `{expected}`"
        );
    }

    // 3. Verify exact unfolded X span on OUTER_CUT entities matches closed-form BA/BD within 1e-3 mm.
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    for entity in parsed
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_OUTER_CUT)
    {
        match *entity {
            DxfEntity::Line { start, end, .. } => {
                x_min = x_min.min(start[0]).min(end[0]);
                x_max = x_max.max(start[0]).max(end[0]);
            }
            DxfEntity::Arc { center, radius, .. } => {
                x_min = x_min.min(center[0] - radius);
                x_max = x_max.max(center[0] + radius);
            }
            _ => {}
        }
    }
    let bd = bend_deduction(90.0, 3.0, 2.0, 0.40);
    let expected_span = 100.0 + 40.0 + 30.0 - 2.0 * bd;
    assert!(
        ((x_max - x_min) - expected_span).abs() < 1e-3,
        "DXF OUTER_CUT span mismatch: actual={}, expected={expected_span}",
        x_max - x_min
    );

    // 4. Verify BEND_UP and BEND_DOWN each carry exactly 1 LINE entity and DIMENSIONS carries callouts.
    let up_count = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Line { layer, .. } if layer == LAYER_BEND_UP))
        .count();
    let down_count = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Line { layer, .. } if layer == LAYER_BEND_DOWN))
        .count();
    let dim_texts: Vec<&str> = parsed
        .entities
        .iter()
        .filter_map(|e| match e {
            DxfEntity::Text { layer, text, .. } if layer == LAYER_DIMENSIONS => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(up_count, 1);
    assert_eq!(down_count, 1);
    assert_eq!(dim_texts.len(), 2);
    assert!(
        dim_texts
            .iter()
            .any(|t| t.contains("UP") && t.contains("90.0"))
    );
    assert!(
        dim_texts
            .iter()
            .any(|t| t.contains("DOWN") && t.contains("90.0"))
    );
}

#[test]
fn invalid_or_open_flat_pattern_refuses_without_writing_partial_file() {
    let model = z_bracket_with_relief();
    let mut bad_open = unfold_flat_pattern(&model).expect("unfold");
    // Break closure on the outer contour.
    if let Some(FlatSegment::Line { to, .. }) = bad_open.outer_contour.last_mut() {
        to[0] += 5.0;
    }

    let out_path = std::env::temp_dir().join(format!(
        "cadio-sheet-metal-invalid-{}.dxf",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&out_path);
    let err = write_dxf_flat_pattern(&bad_open, Unit::Millimetre, &out_path)
        .expect_err("open outer contour must refuse DXF export");
    assert!(
        err.to_string().contains("open"),
        "expected open-contour diagnostic, got: {err}"
    );
    assert!(
        !out_path.exists(),
        "refused DXF export must never leave a partial file on disk"
    );

    // Self-intersecting bowtie contour must also refuse without writing a file.
    let mut bowtie = unfold_flat_pattern(&model).expect("unfold");
    bowtie.outer_contour = vec![
        FlatSegment::Line {
            from: [0.0, 0.0],
            to: [10.0, 10.0],
        },
        FlatSegment::Line {
            from: [10.0, 10.0],
            to: [10.0, 0.0],
        },
        FlatSegment::Line {
            from: [10.0, 0.0],
            to: [0.0, 10.0],
        },
        FlatSegment::Line {
            from: [0.0, 10.0],
            to: [0.0, 0.0],
        },
    ];
    let err_cross = write_dxf_flat_pattern(&bowtie, Unit::Millimetre, &out_path)
        .expect_err("self-intersecting contour must refuse DXF export");
    assert!(err_cross.to_string().contains("self-intersects"));
    assert!(!out_path.exists());
}
