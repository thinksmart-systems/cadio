#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::path::PathBuf;

use cadio_exchange::step::{
    DatumReference, GeometricToleranceKind, PmiTarget, StepAssemblyChild, StepAssemblyNode,
    StepDatum, StepError, StepExportAssembly, StepGeometricTolerance, StepNestedAssembly,
    StepPartSpec, StepPmiData, read_assembly, read_assembly_as, read_assembly_with_pmi,
    read_assembly_with_pmi_as, read_step, read_step_as, read_step_with_pmi, read_step_with_pmi_as,
    step_assembly_text_in_unit, step_nested_assembly_text, step_nested_assembly_with_pmi,
    step_text_in_unit, step_text_with_pmi, write_step_in_unit, write_step_nested_assembly,
    write_step_nested_assembly_in_unit, write_step_with_pmi,
};
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{Body, OccurrencePlacement, Profile, Tolerance, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-w8-ap242-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

fn box_body(w: f64, h: f64, d: f64) -> Body {
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        Tolerance::default(),
    )
    .expect("box body")
}

fn cyl_body(r: f64, d: f64) -> Body {
    extrude(
        &Profile::circle(r),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        Tolerance::default(),
    )
    .expect("cyl body")
}

#[test]
fn three_level_nested_assembly_round_trips_with_composed_world_transforms() {
    let plate = box_body(20.0, 10.0, 4.0);
    let pin = cyl_body(2.0, 8.0);

    // Level 2 sub-assembly: "fastener_cluster" places 2 pins at local offsets.
    let fastener_cluster = StepAssemblyNode::SubAssembly {
        name: "fastener_cluster".to_owned(),
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(StepAssemblyNode::Part {
                name: "pin".to_owned(),
                body: Box::new(pin.clone()),
                color_rgb: Some([0.8, 0.2, 0.2]),
            }),
            placements: vec![
                OccurrencePlacement {
                    x: 5.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 15.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
                OccurrencePlacement {
                    x: -5.0,
                    y: 0.0,
                    z: 2.0,
                    spin: -15.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
            ],
        }],
    };

    // Level 1 sub-assembly: "bracket_module" places a plate and 2 instances of fastener_cluster.
    let bracket_module = StepAssemblyNode::SubAssembly {
        name: "bracket_module".to_owned(),
        children: vec![
            StepAssemblyChild {
                node: std::sync::Arc::new(StepAssemblyNode::Part {
                    name: "plate".to_owned(),
                    body: Box::new(plate.clone()),
                    color_rgb: Some([0.2, 0.4, 0.8]),
                }),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepAssemblyChild {
                node: std::sync::Arc::new(fastener_cluster),
                placements: vec![OccurrencePlacement {
                    x: 10.0,
                    y: 0.0,
                    z: 0.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };

    // Root assembly (Level 0) places bracket_module twice.
    let root = StepNestedAssembly {
        name: "top_assembly".to_owned(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(bracket_module),
            placements: vec![
                OccurrencePlacement {
                    x: 100.0,
                    y: 0.0,
                    z: 0.0,
                    spin: 0.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
                OccurrencePlacement {
                    x: 0.0,
                    y: 50.0,
                    z: 10.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
            ],
        }],
    };

    let text1 = step_nested_assembly_text(&root).expect("render nested");
    let text2 = step_nested_assembly_text(&root).expect("deterministic render");
    assert_eq!(text1, text2, "K0 byte-for-byte determinism");

    let path = scratch("nested_3level.step");
    write_step_nested_assembly(&path, &root).expect("write nested");
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let status = std::process::Command::new(reader)
            .arg(&path)
            .arg("24")
            .arg((1600.0 + 128.0 * std::f64::consts::PI).to_string())
            .args([
                "100", "0", "0", "110", "5", "2", "110", "-5", "2", "0", "50", "10", "-5", "60",
                "12", "5", "60", "12",
            ])
            .status()
            .expect("run independent STEP reader");
        assert!(status.success(), "external STEP assembly transfer failed");
    }
    let back = read_assembly(&path).expect("read nested");

    // 2 bracket_module instances * (1 plate + 2 pins) = 6 leaf instances.
    assert_eq!(back.instances.len(), 6);
    assert_eq!(back.unit, Unit::Millimetre);

    // Instance 0: plate from first bracket_module at (100, 0, 0), spin 0.
    assert_eq!(back.instances[0].name, "plate");
    assert!((back.instances[0].placement.x - 100.0).abs() < 1e-9);
    assert!((back.instances[0].placement.y - 0.0).abs() < 1e-9);
    assert!((back.instances[0].placement.spin - 0.0).abs() < 1e-6);

    // Instance 1: pin #1 from first bracket_module:
    // bracket_module at (100, 0, 0) spin 0 -> cluster at (10, 0, 0) spin 90 -> pin at (5, 0, 2) spin 15
    // world pos = (100, 0, 0) + Rz(0)*[(10, 0, 0) + Rz(90)*(5, 0, 2)] = (110, 5, 2), spin = 105 deg.
    assert_eq!(back.instances[1].name, "pin");
    assert!((back.instances[1].placement.x - 110.0).abs() < 1e-9);
    assert!((back.instances[1].placement.y - 5.0).abs() < 1e-9);
    assert!((back.instances[1].placement.z - 2.0).abs() < 1e-9);
    assert!((back.instances[1].placement.spin - 105.0).abs() < 1e-6);

    // Instance 3: plate from second bracket_module at (0, 50, 10), spin 90.
    assert_eq!(back.instances[3].name, "plate");
    assert!((back.instances[3].placement.x - 0.0).abs() < 1e-9);
    assert!((back.instances[3].placement.y - 50.0).abs() < 1e-9);
    assert!((back.instances[3].placement.z - 10.0).abs() < 1e-9);
    assert!((back.instances[3].placement.spin - 90.0).abs() < 1e-6);

    // Instance 4: pin #1 from second bracket_module:
    // bracket_module at (0, 50, 10) spin 90 -> cluster at (10, 0, 0) spin 90 -> pin at (5, 0, 2) spin 15
    // In bracket_module local: (10, 5, 2), spin 105.
    // Rotated by 90 around Z + (0, 50, 10): (-5, 10 + 50, 12) = (-5, 60, 12), spin = -165 (195 deg).
    assert_eq!(back.instances[4].name, "pin");
    assert!((back.instances[4].placement.x - (-5.0)).abs() < 1e-9);
    assert!((back.instances[4].placement.y - 60.0).abs() < 1e-9);
    assert!((back.instances[4].placement.z - 12.0).abs() < 1e-9);
    assert!((back.instances[4].placement.spin - (-165.0)).abs() < 1e-6);

    // Volumes preserved.
    assert!((mass::volume(&back.instances[0].body) - mass::volume(&plate)).abs() < 1e-6);
    assert!((mass::volume(&back.instances[1].body) - mass::volume(&pin)).abs() < 1e-6);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn nested_products_with_the_same_display_name_keep_distinct_definition_ids() {
    let module = |radius, x| StepAssemblyChild {
        node: std::sync::Arc::new(StepAssemblyNode::SubAssembly {
            name: "module".to_owned(),
            children: vec![StepAssemblyChild {
                node: std::sync::Arc::new(StepAssemblyNode::Part {
                    name: "pin".to_owned(),
                    body: Box::new(cyl_body(radius, 4.0)),
                    color_rgb: None,
                }),
                placements: vec![
                    OccurrencePlacement::at_origin(),
                    OccurrencePlacement {
                        y: 10.0,
                        ..OccurrencePlacement::at_origin()
                    },
                ],
            }],
        }),
        placements: vec![OccurrencePlacement {
            x,
            ..OccurrencePlacement::at_origin()
        }],
    };
    let mut assembly = StepNestedAssembly {
        name: "assembly".to_owned(),
        unit: Unit::Millimetre,
        children: vec![module(1.0, 0.0), module(2.0, 25.0)],
    };
    let path = scratch("nested_same_display_names.step");
    let read = |assembly: &StepNestedAssembly| {
        write_step_nested_assembly(&path, assembly).expect("write same-name nested products");
        read_assembly(&path)
            .expect("read own export with independent same-name definitions")
            .instances
    };

    let instances = read(&assembly);
    assert_eq!(instances.len(), 4);
    assert!(instances.iter().all(|instance| instance.name == "pin"));
    assert_eq!(instances[0].product_id, instances[1].product_id);
    assert_eq!(instances[2].product_id, instances[3].product_id);
    assert_ne!(instances[0].product_id, instances[2].product_id);
    assert_eq!(instances[2].placement.x, 25.0);
    assert!((mass::volume(&instances[0].body) - 4.0 * std::f64::consts::PI).abs() < 1e-6);
    assert!((mass::volume(&instances[2].body) - 16.0 * std::f64::consts::PI).abs() < 1e-6);

    // Changing emitted topology and record numbers must not renumber product identities.
    let StepAssemblyNode::SubAssembly { children, .. } =
        std::sync::Arc::make_mut(&mut assembly.children[0].node)
    else {
        unreachable!()
    };
    let StepAssemblyNode::Part { body, .. } = std::sync::Arc::make_mut(&mut children[0].node)
    else {
        unreachable!()
    };
    **body = box_body(2.0, 2.0, 4.0);
    assert!(
        read(&assembly)
            .iter()
            .map(|instance| &instance.product_id)
            .eq(instances.iter().map(|instance| &instance.product_id))
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn cyclic_multi_node_assembly_is_refused() {
    let plate = box_body(10.0, 10.0, 5.0);
    let flat = StepAssemblyNode::Part {
        name: "plate".to_owned(),
        body: Box::new(plate),
        color_rgb: None,
    };
    let asm = StepNestedAssembly {
        name: "cycle_root".to_owned(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(flat),
            placements: vec![OccurrencePlacement::at_origin()],
        }],
    };
    let mut text = step_nested_assembly_text(&asm).expect("render");
    // Find the NEXT_ASSEMBLY_USAGE_OCCURRENCE line and add a reverse edge child -> parent.
    let nauo_line = text
        .lines()
        .find(|l| l.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE("))
        .expect("nauo")
        .to_owned();
    let refs: Vec<&str> = nauo_line.split('#').skip(2).collect();
    let parent_id = refs[0].split(',').next().unwrap().trim();
    let child_id = refs[1].split(',').next().unwrap().trim();
    let cycle_line = format!(
        "#999999=NEXT_ASSEMBLY_USAGE_OCCURRENCE('99','cycle','',#{child_id},#{parent_id},$);"
    );
    text = text.replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{cycle_line}\nENDSEC;\nEND-ISO-10303-21;"),
    );

    let path = scratch("cyclic_asm.step");
    std::fs::write(&path, &text).expect("write");
    match read_assembly(&path) {
        Err(StepError::Unsupported(msg)) => assert!(msg.contains("cyclic"), "{msg}"),
        other => panic!("expected cyclic assembly error, got {other:?}"),
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn semantic_pmi_round_trips_datums_and_geometric_tolerances() {
    let body = box_body(20.0, 10.0, 5.0);
    let pmi = StepPmiData {
        datums: vec![
            StepDatum {
                label: "A".to_owned(),
                name: "Primary_Base".to_owned(),
                target: PmiTarget::Face(0),
            },
            StepDatum {
                label: "B".to_owned(),
                name: "Secondary_Side".to_owned(),
                target: PmiTarget::Face(2),
            },
        ],
        tolerances: vec![
            StepGeometricTolerance {
                kind: GeometricToleranceKind::Flatness,
                name: "Base_Flatness".to_owned(),
                value: 0.05,
                target: PmiTarget::Face(0),
                datum_references: vec![],
            },
            StepGeometricTolerance {
                kind: GeometricToleranceKind::Perpendicularity,
                name: "Wall_Perp".to_owned(),
                value: 0.1,
                target: PmiTarget::Face(2),
                datum_references: vec![DatumReference {
                    datum_label: "A".to_owned(),
                    precedence: 1,
                }],
            },
            StepGeometricTolerance {
                kind: GeometricToleranceKind::Parallelism,
                name: "Top_Parallel".to_owned(),
                value: 0.08,
                target: PmiTarget::Face(1),
                datum_references: vec![DatumReference {
                    datum_label: "A".to_owned(),
                    precedence: 1,
                }],
            },
            StepGeometricTolerance {
                kind: GeometricToleranceKind::Position,
                name: "Solid_Pos".to_owned(),
                value: 0.25,
                target: PmiTarget::Solid(0),
                datum_references: vec![
                    DatumReference {
                        datum_label: "A".to_owned(),
                        precedence: 1,
                    },
                    DatumReference {
                        datum_label: "B".to_owned(),
                        precedence: 2,
                    },
                ],
            },
        ],
    };

    let text1 = step_text_with_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("write step with pmi");
    let text2 = step_text_with_pmi(&body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("deterministic pmi");
    assert_eq!(text1, text2);
    // The same product owns the solid geometry and its annotations.
    let shapes: Vec<_> = text1
        .lines()
        .filter_map(|line| {
            line.split_once("=PRODUCT_DEFINITION_SHAPE(")
                .map(|(id, _)| id)
        })
        .collect();
    assert_eq!(shapes.len(), 1);
    assert!(text1.contains(&format!("=SHAPE_DEFINITION_REPRESENTATION({},", shapes[0])));
    assert!(
        text1
            .lines()
            .filter(|line| line.contains("=DATUM_FEATURE("))
            .all(|line| line.contains(&format!(",{},", shapes[0])))
    );

    for token in [
        "DATUM_FEATURE(",
        "DATUM(",
        "SHAPE_ASPECT(",
        "FLATNESS_TOLERANCE(",
        "PERPENDICULARITY_TOLERANCE(",
        "PARALLELISM_TOLERANCE(",
        "POSITION_TOLERANCE(",
        "LENGTH_MEASURE_WITH_UNIT(",
        "VALUE_REPRESENTATION_ITEM(",
    ] {
        assert!(text1.contains(token), "missing {token} in PMI STEP");
    }

    let path = scratch("pmi_part.step");
    write_step_with_pmi(&path, &body, Unit::Millimetre, Unit::Millimetre, &pmi)
        .expect("write pmi file");
    let (back_body, report, back_pmi) = read_step_with_pmi(&path).expect("read pmi file");
    assert!(report.diagnostic.closed);
    assert!((mass::volume(&back_body) - mass::volume(&body)).abs() < 1e-6);
    assert_eq!(back_pmi, pmi);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn cross_unit_export_and_import_preserves_geometry_and_pmi_across_units() {
    // 20 x 10 x 5 mm box = 1000 mm^3, with 0.254 mm (= 0.01 in) flatness tolerance.
    let body = box_body(20.0, 10.0, 5.0);
    let pmi = StepPmiData {
        datums: vec![StepDatum {
            label: "A".to_owned(),
            name: "Datum_A".to_owned(),
            target: PmiTarget::Face(0),
        }],
        tolerances: vec![StepGeometricTolerance {
            kind: GeometricToleranceKind::Flatness,
            name: "Flat_A".to_owned(),
            value: 0.254,
            target: PmiTarget::Face(0),
            datum_references: vec![],
        }],
    };

    for (file_unit, expected_token) in [
        (Unit::Millimetre, "SI_UNIT(.MILLI.,.METRE.)"),
        (Unit::Centimetre, "SI_UNIT(.CENTI.,.METRE.)"),
        (Unit::Metre, "SI_UNIT($,.METRE.)"),
        (Unit::Inch, "CONVERSION_BASED_UNIT('INCH'"),
    ] {
        let text =
            step_text_with_pmi(&body, Unit::Millimetre, file_unit, &pmi).expect("export in unit");
        assert!(
            text.contains(expected_token),
            "expected {expected_token} for {file_unit:?}"
        );
        if file_unit == Unit::Inch {
            assert!(text.contains("DIMENSIONAL_EXPONENTS("));
        }

        let path = scratch(&format!("cross_unit_{}.step", file_unit.as_str()));
        std::fs::write(&path, &text).expect("write");

        // Import back as Millimetre -> volume must remain 1000 mm^3, tolerance 0.254 mm.
        let (back_mm, _, pmi_mm) = read_step_with_pmi_as(&path, Unit::Millimetre).expect("as mm");
        assert!(
            (mass::volume(&back_mm) - 1000.0).abs() < 1e-6,
            "volume in mm for {file_unit:?}: {}",
            mass::volume(&back_mm)
        );
        assert!((pmi_mm.tolerances[0].value - 0.254).abs() < 1e-9);

        // Import as Inch -> volume must be 1000 / 25.4^3 in^3, tolerance 0.01 in.
        let (back_in, _, pmi_in) = read_step_with_pmi_as(&path, Unit::Inch).expect("as inch");
        let expected_vol_in = 1000.0 / (25.4_f64.powi(3));
        assert!(
            (mass::volume(&back_in) - expected_vol_in).abs() < 1e-9,
            "volume in in^3 for {file_unit:?}: {}",
            mass::volume(&back_in)
        );
        assert!((pmi_in.tolerances[0].value - 0.01).abs() < 1e-9);

        // Also test plain read_step / write_step_in_unit / read_step_as.
        let (round_doc, unit_doc) = read_step(&path).expect("read_step");
        assert_eq!(unit_doc, Unit::Millimetre);
        assert!((mass::volume(&round_doc) - 1000.0).abs() < 1e-6);

        let plain_path = scratch(&format!("plain_unit_{}.step", file_unit.as_str()));
        write_step_in_unit(&plain_path, &body, Unit::Millimetre, file_unit).expect("write plain");
        let (cm_body, cm_unit) = read_step_as(&plain_path, Unit::Centimetre).expect("read as cm");
        assert_eq!(cm_unit, Unit::Centimetre);
        assert!((mass::volume(&cm_body) - 1.0).abs() < 1e-9);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&plain_path);
    }

    // Verify deterministic text for step_text_in_unit
    assert_eq!(
        step_text_in_unit(&body, Unit::Millimetre, Unit::Inch).unwrap(),
        step_text_in_unit(&body, Unit::Millimetre, Unit::Inch).unwrap()
    );
}

#[test]
fn cross_unit_nested_assembly_with_pmi_round_trips() {
    let plate = box_body(50.8, 25.4, 12.7); // 2 x 1 x 0.5 inches in mm
    let asm = StepNestedAssembly {
        name: "inch_asm".to_owned(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(StepAssemblyNode::Part {
                name: "inch_plate".to_owned(),
                body: Box::new(plate.clone()),
                color_rgb: None,
            }),
            placements: vec![OccurrencePlacement {
                x: 25.4,
                y: 50.8,
                z: 0.0,
                spin: 90.0,
                tilt: 0.0,
                roll: 0.0,
            }],
        }],
    };
    let pmi = StepPmiData {
        datums: vec![StepDatum {
            label: "A".to_owned(),
            name: "DatumA".to_owned(),
            target: PmiTarget::Product("inch_plate".to_owned()),
        }],
        tolerances: vec![StepGeometricTolerance {
            kind: GeometricToleranceKind::Perpendicularity,
            name: "Perp".to_owned(),
            value: 0.254,
            target: PmiTarget::Product("inch_plate".to_owned()),
            datum_references: vec![DatumReference {
                datum_label: "A".to_owned(),
                precedence: 1,
            }],
        }],
    };

    let text = step_nested_assembly_with_pmi(&asm, Unit::Inch, &pmi).expect("render inch asm");
    assert!(text.contains("CONVERSION_BASED_UNIT('INCH'"));

    let path = scratch("inch_nested_pmi.step");
    std::fs::write(&path, &text).expect("write");

    let (back_mm, report, back_pmi_mm) = read_assembly_with_pmi(&path).expect("read mm");
    assert!(report.diagnostic.closed);
    assert_eq!(back_mm.instances.len(), 1);
    assert!((back_mm.instances[0].placement.x - 25.4).abs() < 1e-9);
    assert!((back_mm.instances[0].placement.y - 50.8).abs() < 1e-9);
    assert!((back_mm.instances[0].placement.spin - 90.0).abs() < 1e-6);
    assert!((back_pmi_mm.tolerances[0].value - 0.254).abs() < 1e-9);

    let (back_in, _, back_pmi_in) =
        read_assembly_with_pmi_as(&path, Unit::Inch).expect("read inch");
    assert!((back_in.instances[0].placement.x - 1.0).abs() < 1e-9);
    assert!((back_in.instances[0].placement.y - 2.0).abs() < 1e-9);
    assert!((back_pmi_in.tolerances[0].value - 0.01).abs() < 1e-9);

    // Also verify write_step_nested_assembly_in_unit & step_assembly_text_in_unit & read_assembly_as
    let flat_asm = StepExportAssembly {
        name: "flat_cm".to_owned(),
        unit: Unit::Millimetre,
        parts: vec![StepPartSpec {
            name: "p".to_owned(),
            body: plate,
            color_rgb: None,
            placements: vec![OccurrencePlacement {
                x: 10.0,
                y: 20.0,
                z: 0.0,
                spin: 0.0,
                tilt: 0.0,
                roll: 0.0,
            }],
        }],
    };
    let cm_text = step_assembly_text_in_unit(&flat_asm, Unit::Centimetre).expect("cm text");
    assert!(cm_text.contains("SI_UNIT(.CENTI.,.METRE.)"));
    let path2 = scratch("nested_cm.step");
    write_step_nested_assembly_in_unit(&path2, &asm, Unit::Centimetre).expect("write cm");
    let cm_asm = read_assembly_as(&path2, Unit::Centimetre).expect("read as cm");
    assert!((cm_asm.instances[0].placement.x - 2.54).abs() < 1e-9);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&path2);
}

#[test]
fn product_labels_survive_exchange_without_becoming_identifiers() {
    let mut model = StepNestedAssembly {
        name: "Motor".into(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(StepAssemblyNode::Part {
                name: "pin".into(),
                body: Box::new(box_body(2., 3., 4.)),
                color_rgb: None,
            }),
            placements: vec![OccurrencePlacement::at_origin()],
        }],
    };
    let path = scratch("product-text.step");
    let text = step_nested_assembly_text(&model).unwrap();
    let read = |step: &str| {
        std::fs::write(&path, step).unwrap();
        read_assembly(&path).unwrap().instances.remove(0)
    };
    let part = read(&text);
    let vendor = text.replace("'pin'", r"'\X2\7535673A5F207D275757\X0\ 10\X\D716'");
    let imported = read(&vendor);
    assert_eq!(imported.name, "电机张紧块 10×16");
    assert_eq!(imported.product_id, part.product_id);

    let label = r"'销, (左) O'Brien \X2\0041\X0\ 𠀀";
    let StepAssemblyNode::Part { name, .. } = std::sync::Arc::make_mut(&mut model.children[0].node)
    else {
        unreachable!()
    };
    *name = label.into();
    model.name = "模组, A".into();
    let encoded = step_nested_assembly_text(&model).unwrap();
    assert!(encoded.is_ascii());
    let imported = read(&encoded);
    assert_eq!(imported.name, label);
    assert_eq!(imported.product_id, part.product_id);
    assert_eq!(imported.parents[0].name, model.name);
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        assert!(
            std::process::Command::new(reader)
                .arg(&path)
                .args(["6", "24", "0", "0", "0"])
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::remove_file(path).unwrap();
}
