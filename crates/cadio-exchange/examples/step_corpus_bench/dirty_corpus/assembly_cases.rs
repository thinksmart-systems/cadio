use super::*;

pub(super) fn gen_cat09_rational_nurbs(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::RationalNurbs;
    // 01..02: Rational NURBS planar-cap solids (complex RATIONAL_B_SPLINE_SURFACE with varied weights)
    for (idx, w_mid) in [0.75, 1.5].into_iter().enumerate() {
        let mut body = box_body(20.0, 10.0, 10.0);
        let rat_surf = NurbsSurface::new(
            1,
            1,
            vec![
                vec![Point3::new(-10.0, -5.0, 5.0), Point3::new(-10.0, 5.0, 5.0)],
                vec![Point3::new(10.0, -5.0, 5.0), Point3::new(10.0, 5.0, 5.0)],
            ],
            vec![vec![1.0, w_mid], vec![w_mid, 1.0]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("rational patch");
        let sref = SurfaceRef(body.surfaces.len());
        body.surfaces.push(SurfaceDef::Nurbs(Box::new(rat_surf)));
        for f in &mut body.shells[0].faces {
            if matches!(
                body.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { origin, normal }) if (origin.z - 5.0).abs() < 1e-6 && normal.z > 0.9
            ) {
                f.surface = sref;
                f.sense = Sense::Forward;
                f.domain = Some(Domain::new(0.0, 1.0, 0.0, 1.0));
                for c in f.loops.iter_mut().flat_map(|l| &mut l.coedges) {
                    c.pcurve = None;
                }
            }
        }
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("rational_nurbs_cap_{:02}", idx + 1),
            to_step_mm(&body)?,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(2000.0),
                vol_tol_rel: 1e-2,
                expect_pre_open: false,
                expect_pre_inverted: false,
            },
        )?;
    }
    // 03..04: Trimmed B-spline cap & bored B-spline cap fixtures
    let trimmed_cap =
        include_str!("../../../../../fixtures/exchange/trimmed-bspline-cap.step").to_owned();
    emit_case(
        out_dir,
        cases,
        cat,
        "trimmed_bspline_cap",
        trimmed_cap,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(2000.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
        },
    )?;
    let bored_cap =
        include_str!("../../../../../fixtures/exchange/bored-bspline-cap.step").to_owned();
    emit_case(
        out_dir,
        cases,
        cat,
        "bored_bspline_cap",
        bored_cap,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(2000.0 - 90.0 * PI),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
        },
    )?;
    // 05..06: Toroidal surfaces
    for (idx, (maj, min)) in [(8.0, 2.0), (11.0, 3.0)].into_iter().enumerate() {
        let t = torus_body(maj, min);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("toroidal_solid_{:02}", idx + 1),
            to_step_mm(&t)?,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(2.0 * PI * PI * maj * min * min),
                vol_tol_rel: 2e-2,
                expect_pre_open: false,
                expect_pre_inverted: false,
            },
        )?;
    }
    // 07: Revolution solid (revolved stepped shaft)
    let shaft = revolve(
        &Profile::polyline(&[
            Point2::new(0.0, 0.0),
            Point2::new(6.0, 0.0),
            Point2::new(6.0, 4.0),
            Point2::new(3.0, 4.0),
            Point2::new(3.0, 10.0),
            Point2::new(0.0, 10.0),
        ])
        .expect("shaft profile"),
        plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("stepped shaft");
    emit_case(
        out_dir,
        cases,
        cat,
        "revolution_stepped_shaft",
        to_step_mm(&shaft)?,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(PI * (36.0 * 4.0 + 9.0 * 6.0)),
            vol_tol_rel: 2e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
        },
    )?;
    // 08..09: Linear extrusion & trimmed window B-spline
    let window_cap =
        include_str!("../../../../../fixtures/exchange/trimmed-bspline-window.step").to_owned();
    emit_case(
        out_dir,
        cases,
        cat,
        "trimmed_bspline_window",
        window_cap,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(2000.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
        },
    )?;
    let mitered = include_str!("../../../../../fixtures/exchange/mitered-sector.step").to_owned();
    emit_case(
        out_dir,
        cases,
        cat,
        "mitered_revolution_sector",
        mitered,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(9.0 + 15.0 * PI / 2.0),
            vol_tol_rel: 2e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
        },
    )?;
    // Negative 10: RATIONAL_B_SPLINE_SURFACE weight count mismatch
    let neg_rat_weights = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(1.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(0.,1.,0.));\n\
         #13=CARTESIAN_POINT('',(1.,1.,0.));\n\
         #14=(B_SPLINE_SURFACE_WITH_KNOTS('',1,1,(#10,#11,#12,#13),.UNSPECIFIED.,.F.,.F.,.F.,(2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)RATIONAL_B_SPLINE_SURFACE((1.,1.,1.)));\n\
         #15=ADVANCED_FACE('',(),#14,.T.);\n\
         #16=CLOSED_SHELL('',(#15));\n\
         #17=MANIFOLD_SOLID_BREP('',#16);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_rat_weights")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_rational_surface_weight_mismatch",
        neg_rat_weights,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    // Negative 11: Unknown HYPERBOLA entity refused by name
    let neg_hyperbola = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=HYPERBOLA('',#13,2.,1.);\n\
         #15=GEOMETRIC_CURVE_SET('',(#14));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_hyperbola")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_unknown_hyperbola_entity",
        neg_hyperbola,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 10: Nested multi-level assemblies, transforms, colors, mixed units (11 cases)
// =================================================================================================
pub(super) fn gen_cat10_nested_assemblies(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::NestedAssemblies;
    let b10 = box_body(10.0, 10.0, 10.0); // V = 1000
    let b20 = box_body(20.0, 10.0, 10.0); // V = 2000
    let c5 = cyl_body(5.0, 10.0); // V = 250 * pi

    use std::sync::Arc;
    // 01: 2-level assembly with translated & rotated occurrences
    let asm01 = StepNestedAssembly {
        name: "two_level_asm".into(),
        unit: Unit::Millimetre,
        children: vec![
            StepAssemblyChild {
                placements: vec![OccurrencePlacement::at_origin()],
                node: Arc::new(StepAssemblyNode::Part {
                    name: "base_plate".into(),
                    body: Box::new(b20.clone()),
                    color_rgb: Some([0.2, 0.4, 0.8]),
                }),
            },
            StepAssemblyChild {
                placements: vec![OccurrencePlacement {
                    x: 30.0,
                    y: 5.0,
                    z: 0.0,
                    spin: 30.0_f64.to_radians(),
                    tilt: 0.0,
                    roll: 0.0,
                }],
                node: Arc::new(StepAssemblyNode::Part {
                    name: "boss_block".into(),
                    body: Box::new(b10.clone()),
                    color_rgb: Some([0.8, 0.2, 0.2]),
                }),
            },
        ],
    };
    emit_case(
        out_dir,
        cases,
        cat,
        "nested_2level_translated_rotated",
        step_nested_assembly_text(&asm01).map_err(|e| e.to_string())?,
        DirtyExpectation::RecoverableAssembly {
            expected_instances: 2,
            expected_total_vol: 3000.0,
        },
    )?;

    // 02: 3-level nested sub-assembly hierarchy
    let asm02 = StepNestedAssembly {
        name: "three_level_asm".into(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            placements: vec![OccurrencePlacement {
                x: 10.0,
                y: 0.0,
                z: 0.0,
                spin: 0.0,
                tilt: 0.0,
                roll: 0.0,
            }],
            node: Arc::new(StepAssemblyNode::SubAssembly {
                name: "sub_frame".into(),
                children: vec![
                    StepAssemblyChild {
                        placements: vec![OccurrencePlacement::at_origin()],
                        node: Arc::new(StepAssemblyNode::Part {
                            name: "cube_a".into(),
                            body: Box::new(b10.clone()),
                            color_rgb: Some([0.1, 0.7, 0.3]),
                        }),
                    },
                    StepAssemblyChild {
                        placements: vec![OccurrencePlacement {
                            x: 0.0,
                            y: 20.0,
                            z: 0.0,
                            spin: FRAC_PI_2,
                            tilt: 0.0,
                            roll: 0.0,
                        }],
                        node: Arc::new(StepAssemblyNode::SubAssembly {
                            name: "leaf_group".into(),
                            children: vec![StepAssemblyChild {
                                placements: vec![OccurrencePlacement {
                                    x: 0.0,
                                    y: 0.0,
                                    z: 15.0,
                                    spin: 0.0,
                                    tilt: 0.0,
                                    roll: 0.0,
                                }],
                                node: Arc::new(StepAssemblyNode::Part {
                                    name: "pin_cyl".into(),
                                    body: Box::new(c5.clone()),
                                    color_rgb: Some([0.9, 0.8, 0.1]),
                                }),
                            }],
                        }),
                    },
                ],
            }),
        }],
    };
    emit_case(
        out_dir,
        cases,
        cat,
        "nested_3level_subassembly",
        step_nested_assembly_text(&asm02).map_err(|e| e.to_string())?,
        DirtyExpectation::RecoverableAssembly {
            expected_instances: 2,
            expected_total_vol: 1000.0 + 250.0 * PI,
        },
    )?;

    // 03..06: Styled, multi-instance, curved-mix assemblies
    for (idx, count) in [3usize, 4, 2, 3].into_iter().enumerate() {
        let children: Vec<StepAssemblyChild> = (0..count)
            .map(|k| StepAssemblyChild {
                placements: vec![OccurrencePlacement {
                    x: (k as f64) * 25.0,
                    y: (k as f64) * 5.0,
                    z: 0.0,
                    spin: (k as f64) * 0.25,
                    tilt: 0.0,
                    roll: 0.0,
                }],
                node: Arc::new(StepAssemblyNode::Part {
                    name: format!("part_{idx}_{k}"),
                    body: Box::new(if k % 2 == 0 { b10.clone() } else { c5.clone() }),
                    color_rgb: Some([0.2 + 0.15 * k as f64, 0.5, 0.7]),
                }),
            })
            .collect();
        let expected_vol: f64 = (0..count)
            .map(|k| if k % 2 == 0 { 1000.0 } else { 250.0 * PI })
            .sum();
        let asm = StepNestedAssembly {
            name: format!("styled_multi_{idx}"),
            unit: Unit::Millimetre,
            children,
        };
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("assembly_styled_multi_{:02}", idx + 1),
            step_nested_assembly_text(&asm).map_err(|e| e.to_string())?,
            DirtyExpectation::RecoverableAssembly {
                expected_instances: count,
                expected_total_vol: expected_vol,
            },
        )?;
    }

    // 07: Mixed-unit assembly (mm root + INCH child part in separate GLOBAL_UNIT_ASSIGNED_CONTEXT)
    emit_case(
        out_dir,
        cases,
        cat,
        "mixed_unit_assembly_mm_and_inch",
        build_mixed_unit_assembly_step(25.4, "INCH", 25.4),
        DirtyExpectation::RecoverableAssembly {
            expected_instances: 2,
            expected_total_vol: 1000.0 + 25.4_f64.powi(3),
        },
    )?;

    // 08: Mixed-unit assembly (mm root + CENTI child part in separate GLOBAL_UNIT_ASSIGNED_CONTEXT)
    emit_case(
        out_dir,
        cases,
        cat,
        "mixed_unit_assembly_mm_and_cm",
        build_mixed_unit_assembly_step(10.0, "CENTIMETRE", 10.0),
        DirtyExpectation::RecoverableAssembly {
            expected_instances: 2,
            expected_total_vol: 1000.0 + 10.0_f64.powi(3),
        },
    )?;

    // 09: Hand-authored assembly-two-plates fixture
    let two_plates =
        include_str!("../../../../../fixtures/exchange/assembly-two-plates.step").to_owned();
    emit_case(
        out_dir,
        cases,
        cat,
        "assembly_two_plates_reversed_bounds",
        two_plates,
        DirtyExpectation::RecoverableAssembly {
            expected_instances: 2,
            expected_total_vol: 4000.0,
        },
    )?;

    // Negative 10: Cyclic NEXT_ASSEMBLY_USAGE_OCCURRENCE graph (A -> B -> A)
    let neg_cyclic_asm = format!(
        "{}#10=APPLICATION_CONTEXT('core');\n\
         #11=PRODUCT_CONTEXT('',#10,'mechanical');\n\
         #12=PRODUCT('A','A','',(#11));\n\
         #13=PRODUCT_DEFINITION_FORMATION('','',#12);\n\
         #14=PRODUCT_DEFINITION_CONTEXT('part',#10,'design');\n\
         #15=PRODUCT_DEFINITION('dA','',#13,#14);\n\
         #16=PRODUCT('B','B','',(#11));\n\
         #17=PRODUCT_DEFINITION_FORMATION('','',#16);\n\
         #18=PRODUCT_DEFINITION('dB','',#17,#14);\n\
         #19=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u1','u1','',#15,#18,$);\n\
         #20=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u2','u2','',#18,#15,$);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_cyclic_asm")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_cyclic_assembly_graph",
        neg_cyclic_asm,
        DirtyExpectation::UnrecoverableRefusal,
    )?;

    // Negative 11: Assembly usage missing CONTEXT_DEPENDENT_SHAPE_REPRESENTATION / transform
    let neg_missing_xf = format!(
        "{}#10=APPLICATION_CONTEXT('core');\n\
         #11=PRODUCT_CONTEXT('',#10,'mechanical');\n\
         #12=PRODUCT('Root','Root','',(#11));\n\
         #13=PRODUCT_DEFINITION_FORMATION('','',#12);\n\
         #14=PRODUCT_DEFINITION_CONTEXT('part',#10,'design');\n\
         #15=PRODUCT_DEFINITION('dRoot','',#13,#14);\n\
         #16=PRODUCT('Child','Child','',(#11));\n\
         #17=PRODUCT_DEFINITION_FORMATION('','',#16);\n\
         #18=PRODUCT_DEFINITION('dChild','',#17,#14);\n\
         #19=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u1','u1','',#15,#18,$);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_missing_transform")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_assembly_missing_transform",
        neg_missing_xf,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

/// Build a self-contained mixed-unit assembly with a 10x10x10 mm cube in a `MILLI` representation
/// context and a 1x1x1 unit cube in a separate `CONVERSION_BASED_UNIT` representation context.
fn build_mixed_unit_assembly_step(factor_mm: f64, unit_name: &str, _scale: f64) -> String {
    fn cube_entities(base_id: u64, size: f64) -> (String, u64) {
        let mut s = String::new();
        let b = base_id;
        let coords = [
            (0.0, 0.0, 0.0),
            (size, 0.0, 0.0),
            (size, size, 0.0),
            (0.0, size, 0.0),
            (0.0, 0.0, size),
            (size, 0.0, size),
            (size, size, size),
            (0.0, size, size),
        ];
        for (i, (x, y, z)) in coords.iter().enumerate() {
            s.push_str(&format!(
                "#{}=CARTESIAN_POINT('',({x},{y},{z}));\n",
                b + i as u64
            ));
            s.push_str(&format!(
                "#{}=VERTEX_POINT('',#{});\n",
                b + 10 + i as u64,
                b + i as u64
            ));
        }
        let dirs = [
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 1.0),
            (-1.0, 0.0, 0.0),
            (0.0, -1.0, 0.0),
            (0.0, 0.0, -1.0),
        ];
        for (i, (dx, dy, dz)) in dirs.iter().enumerate() {
            s.push_str(&format!(
                "#{}=DIRECTION('',({dx},{dy},{dz}));\n",
                b + 20 + i as u64
            ));
            s.push_str(&format!(
                "#{}=VECTOR('',#{},{size});\n",
                b + 30 + i as u64,
                b + 20 + i as u64
            ));
        }
        // 12 edges: (v0, v1, vec_idx)
        let edges = [
            (0, 1, 0),
            (1, 2, 1),
            (2, 3, 3),
            (3, 0, 4),
            (4, 5, 0),
            (5, 6, 1),
            (6, 7, 3),
            (7, 4, 4),
            (0, 4, 2),
            (1, 5, 2),
            (2, 6, 2),
            (3, 7, 2),
        ];
        for (i, &(va, vb, vi)) in edges.iter().enumerate() {
            let line_id = b + 40 + i as u64;
            let edge_id = b + 60 + i as u64;
            s.push_str(&format!(
                "#{line_id}=LINE('',#{},#{});\n",
                b + va as u64,
                b + 30 + vi as u64
            ));
            s.push_str(&format!(
                "#{edge_id}=EDGE_CURVE('',#{},#{},#{line_id},.T.);\n",
                b + 10 + va as u64,
                b + 10 + vb as u64
            ));
        }
        // 6 faces: (origin_pt, norm_dir, ref_dir, [(edge_idx, sense); 4])
        let faces = [
            (0, 5, 0, [(3, false), (2, false), (1, false), (0, false)]),
            (4, 2, 0, [(4, true), (5, true), (6, true), (7, true)]),
            (0, 4, 0, [(0, true), (9, true), (4, false), (8, false)]),
            (1, 0, 1, [(1, true), (10, true), (5, false), (9, false)]),
            (2, 1, 3, [(2, true), (11, true), (6, false), (10, false)]),
            (3, 3, 4, [(3, true), (8, true), (7, false), (11, false)]),
        ];
        let mut face_refs = Vec::new();
        for (fi, &(opt, nd, rd, oes)) in faces.iter().enumerate() {
            let fb = b + 100 + (fi as u64) * 10;
            s.push_str(&format!(
                "#{}=AXIS2_PLACEMENT_3D('',#{},#{},#{});\n",
                fb,
                b + opt as u64,
                b + 20 + nd as u64,
                b + 20 + rd as u64
            ));
            s.push_str(&format!("#{}=PLANE('',#{});\n", fb + 1, fb));
            let mut oe_ids = Vec::new();
            for (oi, &(ei, fwd)) in oes.iter().enumerate() {
                let oid = fb + 2 + oi as u64;
                let flag = if fwd { ".T." } else { ".F." };
                s.push_str(&format!(
                    "#{oid}=ORIENTED_EDGE('',*,*,#{},{flag});\n",
                    b + 60 + ei as u64
                ));
                oe_ids.push(format!("#{oid}"));
            }
            s.push_str(&format!(
                "#{}=EDGE_LOOP('',({}));\n",
                fb + 6,
                oe_ids.join(",")
            ));
            s.push_str(&format!(
                "#{}=FACE_OUTER_BOUND('',#{},.T.);\n",
                fb + 7,
                fb + 6
            ));
            s.push_str(&format!(
                "#{}=ADVANCED_FACE('',(#{}),#{},.T.);\n",
                fb + 8,
                fb + 7,
                fb + 1
            ));
            face_refs.push(format!("#{}", fb + 8));
        }
        let shell_id = b + 170;
        let solid_id = b + 171;
        s.push_str(&format!(
            "#{shell_id}=CLOSED_SHELL('',({}));\n",
            face_refs.join(",")
        ));
        s.push_str(&format!(
            "#{solid_id}=MANIFOLD_SOLID_BREP('',#{shell_id});\n"
        ));
        (s, solid_id)
    }

    let (mm_cube, mm_solid) = cube_entities(200, 10.0);
    let (conv_cube, conv_solid) = cube_entities(500, 1.0);
    format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Mixed unit assembly mm + {unit_name}'),'2;1');\n\
         FILE_NAME('mixed_asm.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','dirty_corpus','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=APPLICATION_CONTEXT('automotive design');\n\
         #2=PRODUCT_CONTEXT('',#1,'mechanical');\n\
         #3=PRODUCT_DEFINITION_CONTEXT('part',#1,'design');\n\
         #10=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #11=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #12=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
         #13=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#10,#11,#12))REPRESENTATION_CONTEXT('mm_ctx','3D'));\n\
         #14=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE({factor_mm}),#10);\n\
         #15=(CONVERSION_BASED_UNIT('{unit_name}',#14)LENGTH_UNIT()NAMED_UNIT(*));\n\
         #16=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#15,#11,#12))REPRESENTATION_CONTEXT('conv_ctx','3D'));\n\
         #20=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #21=CARTESIAN_POINT('',(40.,0.,0.));\n\
         #22=DIRECTION('',(0.,0.,1.));\n\
         #23=DIRECTION('',(1.,0.,0.));\n\
         #24=AXIS2_PLACEMENT_3D('',#20,#22,#23);\n\
         #25=AXIS2_PLACEMENT_3D('',#21,#22,#23);\n\
         #30=PRODUCT('asm_root','asm_root','',(#2));\n\
         #31=PRODUCT_DEFINITION_FORMATION('','',#30);\n\
         #32=PRODUCT_DEFINITION('d_root','',#31,#3);\n\
         #33=PRODUCT_DEFINITION_SHAPE('','',#32);\n\
         #34=SHAPE_REPRESENTATION('asm_root',(#24,#25),#13);\n\
         #35=SHAPE_DEFINITION_REPRESENTATION(#33,#34);\n\
         #40=PRODUCT('mm_part','mm_part','',(#2));\n\
         #41=PRODUCT_DEFINITION_FORMATION('','',#40);\n\
         #42=PRODUCT_DEFINITION('d_mm','',#41,#3);\n\
         #43=PRODUCT_DEFINITION_SHAPE('','',#42);\n\
         {mm_cube}\
         #44=ADVANCED_BREP_SHAPE_REPRESENTATION('mm_part',(#{mm_solid},#24),#13);\n\
         #45=SHAPE_DEFINITION_REPRESENTATION(#43,#44);\n\
         #50=PRODUCT('conv_part','conv_part','',(#2));\n\
         #51=PRODUCT_DEFINITION_FORMATION('','',#50);\n\
         #52=PRODUCT_DEFINITION('d_conv','',#51,#3);\n\
         #53=PRODUCT_DEFINITION_SHAPE('','',#52);\n\
         {conv_cube}\
         #54=ADVANCED_BREP_SHAPE_REPRESENTATION('conv_part',(#{conv_solid},#24),#16);\n\
         #55=SHAPE_DEFINITION_REPRESENTATION(#53,#54);\n\
         #60=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u_mm','u_mm','',#32,#42,$);\n\
         #61=PRODUCT_DEFINITION_SHAPE('','',#60);\n\
         #62=ITEM_DEFINED_TRANSFORMATION('','',#24,#24);\n\
         #63=(REPRESENTATION_RELATIONSHIP('','',#44,#34)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#62)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
         #64=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#63,#61);\n\
         #70=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u_conv','u_conv','',#32,#52,$);\n\
         #71=PRODUCT_DEFINITION_SHAPE('','',#70);\n\
         #72=ITEM_DEFINED_TRANSFORMATION('','',#24,#25);\n\
         #73=(REPRESENTATION_RELATIONSHIP('','',#54,#34)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#72)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
         #74=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#73,#71);\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    )
}
