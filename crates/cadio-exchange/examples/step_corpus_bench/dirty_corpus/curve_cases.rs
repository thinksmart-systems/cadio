use super::*;

pub(super) fn gen_cat06_periodic_seams(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::PeriodicSeams;
    // 01..03: Cylinders with distinct radii & rotated ref_directions
    for (idx, (r, h, rx, ry)) in [
        (5.0, 10.0, 0.8660254037844386, 0.5),
        (7.0, 14.0, 0.0, 1.0),
        (
            4.0,
            8.0,
            -std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let raw = to_step_mm(&cyl_body(r, h))?;
        let rotated = raw.replacen(
            "DIRECTION('',(1.,0.,0.))",
            &format!("DIRECTION('',({rx},{ry},0.))"),
            1,
        );
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("rotated_cyl_seam_{:02}", idx + 1),
            rotated,
            DirtyExpectation::solid(PI * r * r * h, 2e-2),
        )?;
    }
    // 04..05: Frustum cones with rotated seams
    for (idx, (rb, rt, h)) in [(6.0, 3.0, 9.0), (8.0, 4.0, 12.0)].into_iter().enumerate() {
        let f = cone_body(rb, rt, h);
        let expected_v = PI * h / 3.0 * (rb * rb + rb * rt + rt * rt);
        let raw = to_step_mm(&f)?;
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("periodic_cone_seam_{:02}", idx + 1),
            raw,
            DirtyExpectation::solid(expected_v, 2e-2),
        )?;
    }
    // 06..07: Tori with periodic U & V seams
    for (idx, (maj, min)) in [(8.0, 2.5), (12.0, 3.0)].into_iter().enumerate() {
        let t = torus_body(maj, min);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("periodic_torus_seam_{:02}", idx + 1),
            to_step_mm(&t)?,
            DirtyExpectation::solid(2.0 * PI * PI * maj * min * min, 2e-2),
        )?;
    }
    // 08: Self-authored D-lug (`single_solid.step` family with rotated circle ref_dirs & reversed senses)
    let single_solid =
        include_str!("../../../../../fixtures/exchange/single_solid.step").to_owned();
    emit_case(
        out_dir,
        cases,
        cat,
        "curved_lug_rotated_arc_seams",
        single_solid,
        DirtyExpectation::solid(2400.0 + 180.0 * PI, 1e-2),
    )?;
    // 09: Bored cylindrical sleeve (inner & outer periodic seams!)
    let sleeve = revolve(
        &Profile::polyline(&[
            Point2::new(4.0, 0.0),
            Point2::new(8.0, 0.0),
            Point2::new(8.0, 12.0),
            Point2::new(4.0, 12.0),
        ])
        .expect("sleeve profile"),
        plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("sleeve");
    emit_case(
        out_dir,
        cases,
        cat,
        "dual_periodic_cylinder_sleeve",
        to_step_mm(&sleeve)?,
        DirtyExpectation::solid(PI * (64.0 - 16.0) * 12.0, 2e-2),
    )?;
    // Negative 10: Open cylinder missing top cap (unclosed periodic rim)
    let open_cyl_step = drop_last_face_from_step_shell(&to_step_mm(&cyl_body(5.0, 10.0))?);
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_open_cylinder_missing_cap",
        open_cyl_step,
        DirtyExpectation::UnrecoverableOpenShell {
            min_surviving_faces: 2,
        },
    )?;
    // Negative 11: Negative minor radius TOROIDAL_SURFACE
    let neg_torus = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=TOROIDAL_SURFACE('',#13,8.,-2.);\n\
         #15=ADVANCED_FACE('',(),#14,.T.);\n\
         #16=CLOSED_SHELL('',(#15));\n\
         #17=MANIFOLD_SOLID_BREP('',#16);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_neg_torus")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_negative_torus_minor_radius",
        neg_torus,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 7: Imperial & mixed units (SI prefixes, INCH, FOOT, MIL, DEGREE) (11 cases)
// =================================================================================================
pub(super) fn gen_cat07_units(out_dir: &Path, cases: &mut Vec<DirtyCase>) -> Result<(), String> {
    let cat = DirtyCategory::Units;
    // 01: SI MILLI
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_si_milli",
        scaled_box_step_with_unit(
            20.0,
            10.0,
            10.0,
            1.0,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));",
        )?,
        DirtyExpectation::solid(2000.0, 1e-6),
    )?;
    // 02: SI CENTI
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_si_centi",
        scaled_box_step_with_unit(
            20.0,
            10.0,
            10.0,
            10.0,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));",
        )?,
        DirtyExpectation::solid(2000.0, 1e-6),
    )?;
    // 03: SI DECI
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_si_deci",
        scaled_box_step_with_unit(
            20.0,
            10.0,
            10.0,
            100.0,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.DECI.,.METRE.));",
        )?,
        DirtyExpectation::solid(2000.0, 1e-6),
    )?;
    // 04: SI METRE
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_si_metre",
        scaled_box_step_with_unit(
            20.0,
            10.0,
            10.0,
            1000.0,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.));",
        )?,
        DirtyExpectation::solid(2000.0, 1e-6),
    )?;
    // 05: INCH (25.4 mm)
    let inch_vol = 25.4 * 12.7 * 12.7;
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_imperial_inch",
        scaled_box_step_with_unit(
            25.4,
            12.7,
            12.7,
            25.4,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9001);\n\
             #9003=(CONVERSION_BASED_UNIT('INCH',#9002)LENGTH_UNIT()NAMED_UNIT(*));",
        )?,
        DirtyExpectation::solid(inch_vol, 1e-6),
    )?;
    // 06: FOOT direct (304.8 mm)
    let foot_vol = 30.48 * 15.24 * 15.24;
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_imperial_foot_direct",
        scaled_box_step_with_unit(
            30.48,
            15.24,
            15.24,
            304.8,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(304.8),#9001);\n\
             #9003=(CONVERSION_BASED_UNIT('FOOT',#9002)LENGTH_UNIT()NAMED_UNIT(*));",
        )?,
        DirtyExpectation::solid(foot_vol, 1e-6),
    )?;
    // 07: FOOT chained (12 * INCH -> 25.4 * MM)
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_imperial_foot_chained",
        scaled_box_step_with_unit(
            30.48,
            15.24,
            15.24,
            304.8,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9001);\n\
             #9003=(CONVERSION_BASED_UNIT('INCH',#9002)LENGTH_UNIT()NAMED_UNIT(*));\n\
             #9004=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(12.0),#9003);\n\
             #9005=(CONVERSION_BASED_UNIT('FOOT',#9004)LENGTH_UNIT()NAMED_UNIT(*));",
        )?,
        DirtyExpectation::solid(foot_vol, 1e-6),
    )?;
    // 08: MIL chained (0.001 * INCH -> 25.4 * MM = 0.0254 mm)
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_imperial_mil_chained",
        scaled_box_step_with_unit(
            25.4,
            12.7,
            12.7,
            0.0254,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9001);\n\
             #9003=(CONVERSION_BASED_UNIT('INCH',#9002)LENGTH_UNIT()NAMED_UNIT(*));\n\
             #9004=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.001),#9003);\n\
             #9005=(CONVERSION_BASED_UNIT('MIL',#9004)LENGTH_UNIT()NAMED_UNIT(*));",
        )?,
        DirtyExpectation::solid(inch_vol, 1e-6),
    )?;
    // 09: Standalone CONVERSION_BASED_UNIT('DEGREE') alongside INCH length unit
    emit_case(
        out_dir,
        cases,
        cat,
        "unit_inch_with_degree_angle",
        scaled_box_step_with_unit(
            25.4,
            12.7,
            12.7,
            25.4,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9001);\n\
             #9003=(CONVERSION_BASED_UNIT('INCH',#9002)LENGTH_UNIT()NAMED_UNIT(*));\n\
             #9004=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
             #9005=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#9004);\n\
             #9006=CONVERSION_BASED_UNIT('DEGREE',#9005);",
        )?,
        DirtyExpectation::solid(inch_vol, 1e-6),
    )?;
    // Negative 10: Zero conversion factor
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_zero_conversion_factor",
        scaled_box_step_with_unit(
            20.0,
            10.0,
            10.0,
            1.0,
            "#9001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.0),#9001);\n\
             #9003=(CONVERSION_BASED_UNIT('INCH',#9002)LENGTH_UNIT()NAMED_UNIT(*));",
        )?,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    // Negative 11: Cyclic conversion unit chain
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_cyclic_conversion_unit",
        scaled_box_step_with_unit(
            20.0,
            10.0,
            10.0,
            1.0,
            "#9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(2.0),#9005);\n\
             #9003=(CONVERSION_BASED_UNIT('UNIT_A',#9002)LENGTH_UNIT()NAMED_UNIT(*));\n\
             #9004=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(3.0),#9003);\n\
             #9005=(CONVERSION_BASED_UNIT('UNIT_B',#9004)LENGTH_UNIT()NAMED_UNIT(*));",
        )?,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 8: Basis curves (TRIMMED_CURVE, COMPOSITE_CURVE, OFFSET_CURVE_3D, generators) (11 cases)
// =================================================================================================
pub(super) fn gen_cat08_basis_curves(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::BasisCurves;
    // 01: TRIMMED_CURVE on LINE (parameter, point, mixed, sense=.F.)
    let trim_lines = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(4.,0.,0.));\n\
         #13=DIRECTION('',(1.,0.,0.));\n\
         #14=VECTOR('',#13,1.);\n\
         #15=LINE('',#10,#14);\n\
         #16=TRIMMED_CURVE('',#15,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(10.)),.T.,.PARAMETER.);\n\
         #17=TRIMMED_CURVE('',#15,(#12),(#11),.T.,.CARTESIAN.);\n\
         #18=TRIMMED_CURVE('',#15,(PARAMETER_VALUE(10.)),(#12),.F.,.UNSPECIFIED.);\n\
         #19=GEOMETRIC_CURVE_SET('',(#16,#17,#18));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("trim_lines")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "trimmed_curve_line_variants",
        trim_lines,
        DirtyExpectation::RecoverableWire { min_edges: 3 },
    )?;
    // 02: TRIMMED_CURVE on CIRCLE & ELLIPSE with DEGREE angle unit & sense=.F.
    let trim_conics = format!(
        "{}#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#2);\n\
         #4=(CONVERSION_BASED_UNIT('DEGREE',#3)NAMED_UNIT(*)PLANE_ANGLE_UNIT());\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=CIRCLE('',#13,8.);\n\
         #15=ELLIPSE('',#13,10.,5.);\n\
         #16=TRIMMED_CURVE('',#14,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(90.)),.T.,.PARAMETER.);\n\
         #17=TRIMMED_CURVE('',#14,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(90.)),.F.,.PARAMETER.);\n\
         #18=TRIMMED_CURVE('',#15,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(180.)),.T.,.PARAMETER.);\n\
         #19=TRIMMED_CURVE('',#15,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(90.)),.F.,.PARAMETER.);\n\
         #20=GEOMETRIC_CURVE_SET('',(#16,#17,#18,#19));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("trim_conics_deg")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "trimmed_curve_circle_ellipse_deg",
        trim_conics,
        DirtyExpectation::RecoverableWire { min_edges: 4 },
    )?;
    // 03: TRIMMED_CURVE on polynomial & rational B-spline curves (param + point bounds + .F.)
    let trim_nurbs = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(5.,4.,0.));\n\
         #12=CARTESIAN_POINT('',(10.,4.,0.));\n\
         #13=CARTESIAN_POINT('',(15.,0.,0.));\n\
         #14=B_SPLINE_CURVE_WITH_KNOTS('',3,(#10,#11,#12,#13),.UNSPECIFIED.,.F.,.F.,(4,4),(0.,1.),.UNSPECIFIED.);\n\
         #15=(BOUNDED_CURVE()B_SPLINE_CURVE(2,(#10,#11,#13),.UNSPECIFIED.,.F.,.F.)B_SPLINE_CURVE_WITH_KNOTS((3,3),(0.,1.),.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE((1.,0.7071067811865476,1.))REPRESENTATION_ITEM(''));\n\
         #16=TRIMMED_CURVE('',#14,(PARAMETER_VALUE(0.2)),(PARAMETER_VALUE(0.8)),.T.,.PARAMETER.);\n\
         #17=TRIMMED_CURVE('',#14,(PARAMETER_VALUE(0.2)),(PARAMETER_VALUE(0.8)),.F.,.PARAMETER.);\n\
         #18=TRIMMED_CURVE('',#15,(PARAMETER_VALUE(0.1)),(PARAMETER_VALUE(0.9)),.T.,.PARAMETER.);\n\
         #19=GEOMETRIC_CURVE_SET('',(#16,#17,#18));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("trim_nurbs")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "trimmed_curve_poly_and_rational_nurbs",
        trim_nurbs,
        DirtyExpectation::RecoverableWire { min_edges: 3 },
    )?;
    // 04: COMPOSITE_CURVE with mixed degrees (deg 1 + deg 2 + deg 3) and same_sense=.F.
    let comp_mixed = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(15.,5.,0.));\n\
         #13=CARTESIAN_POINT('',(20.,0.,0.));\n\
         #14=CARTESIAN_POINT('',(25.,3.,0.));\n\
         #15=CARTESIAN_POINT('',(30.,3.,0.));\n\
         #16=CARTESIAN_POINT('',(35.,0.,0.));\n\
         #17=POLYLINE('',(#10,#11));\n\
         #18=B_SPLINE_CURVE_WITH_KNOTS('',2,(#13,#12,#11),.UNSPECIFIED.,.F.,.F.,(3,3),(0.,1.),.UNSPECIFIED.);\n\
         #19=B_SPLINE_CURVE_WITH_KNOTS('',3,(#13,#14,#15,#16),.UNSPECIFIED.,.F.,.F.,(4,4),(0.,1.),.UNSPECIFIED.);\n\
         #20=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#17);\n\
         #21=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.F.,#18);\n\
         #22=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#19);\n\
         #23=COMPOSITE_CURVE('',(#20,#21,#22),.F.);\n\
         #24=TRIMMED_CURVE('',#23,(PARAMETER_VALUE(0.1)),(PARAMETER_VALUE(0.9)),.T.,.PARAMETER.);\n\
         #25=GEOMETRIC_CURVE_SET('',(#23,#24));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("composite_mixed_deg")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "composite_curve_mixed_degree_and_sense",
        comp_mixed,
        DirtyExpectation::RecoverableWire { min_edges: 2 },
    )?;
    // 05: OFFSET_CURVE_3D on LINE, CIRCLE, and B_SPLINE_CURVE_WITH_KNOTS
    let offset_curves = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(1.,0.,0.));\n\
         #12=DIRECTION('',(0.,0.,1.));\n\
         #13=VECTOR('',#11,10.);\n\
         #14=LINE('',#10,#13);\n\
         #15=AXIS2_PLACEMENT_3D('',#10,#12,#11);\n\
         #16=CIRCLE('',#15,6.);\n\
         #17=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #18=CARTESIAN_POINT('',(5.,3.,0.));\n\
         #19=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #20=B_SPLINE_CURVE_WITH_KNOTS('',2,(#17,#18,#19),.UNSPECIFIED.,.F.,.F.,(3,3),(0.,1.),.UNSPECIFIED.);\n\
         #21=OFFSET_CURVE_3D('',#14,2.5,.F.,#12);\n\
         #22=OFFSET_CURVE_3D('',#16,1.5,.F.,#12);\n\
         #23=OFFSET_CURVE_3D('',#20,1.0,.F.,#12);\n\
         #24=GEOMETRIC_CURVE_SET('',(#21,#22,#23));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("offset_curves_3d")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "offset_curve_3d_line_circle_nurbs",
        offset_curves,
        DirtyExpectation::RecoverableWire { min_edges: 3 },
    )?;
    // 06: Solid whose EDGE_CURVE directly references a TRIMMED_CURVE on LINE
    let raw_box = to_step_mm(&box_body(20.0, 10.0, 10.0))?;
    let trimmed_edge_box = wrap_first_line_edge_in_trimmed_curve(&raw_box);
    emit_case(
        out_dir,
        cases,
        cat,
        "solid_with_trimmed_curve_edge",
        trimmed_edge_box,
        DirtyExpectation::solid(2000.0, 1e-2),
    )?;
    // 07: SURFACE_OF_REVOLUTION ring solid
    let rev_cyl = revolve(
        &Profile::polyline(&[
            Point2::new(4.0, -5.0),
            Point2::new(8.0, -5.0),
            Point2::new(8.0, 5.0),
            Point2::new(4.0, 5.0),
        ])
        .expect("ring profile"),
        plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("revolved ring");
    let rev_vol = mass::volume(&rev_cyl);
    emit_case(
        out_dir,
        cases,
        cat,
        "revolved_ring_solid",
        to_step_mm(&rev_cyl)?,
        DirtyExpectation::solid(rev_vol, 2e-2),
    )?;
    // 08: SURFACE_OF_LINEAR_EXTRUSION solid (elliptical prism)
    let ell_pts: Vec<Point2> = (0..32)
        .map(|i| {
            let a = 2.0 * PI * i as f64 / 32.0;
            Point2::new(8.0 * a.cos(), 4.0 * a.sin())
        })
        .collect();
    let ell_prism = extrude(
        &Profile::polyline(&ell_pts).expect("ell profile"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("ell prism");
    let ell_v = mass::volume(&ell_prism);
    emit_case(
        out_dir,
        cases,
        cat,
        "extruded_curved_profile_solid",
        to_step_mm(&ell_prism)?,
        DirtyExpectation::solid(ell_v, 2e-2),
    )?;
    // 09: Closed quarter-cylinder solid whose curved face is a SURFACE_OF_LINEAR_EXTRUSION
    // generated by a TRIMMED_CURVE on a CIRCLE ([0, pi/2], r = 5, h = 10; exact V = 62.5 * pi).
    let trim_gen_solid = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(5.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(0.,5.,0.));\n\
         #13=CARTESIAN_POINT('',(0.,0.,10.));\n\
         #14=CARTESIAN_POINT('',(5.,0.,10.));\n\
         #15=CARTESIAN_POINT('',(0.,5.,10.));\n\
         #20=VERTEX_POINT('',#10);\n\
         #21=VERTEX_POINT('',#11);\n\
         #22=VERTEX_POINT('',#12);\n\
         #23=VERTEX_POINT('',#13);\n\
         #24=VERTEX_POINT('',#14);\n\
         #25=VERTEX_POINT('',#15);\n\
         #30=DIRECTION('',(1.,0.,0.));\n\
         #31=DIRECTION('',(0.,1.,0.));\n\
         #32=DIRECTION('',(0.,0.,1.));\n\
         #33=DIRECTION('',(-1.,0.,0.));\n\
         #34=DIRECTION('',(0.,-1.,0.));\n\
         #35=DIRECTION('',(0.,0.,-1.));\n\
         #36=VECTOR('',#30,5.);\n\
         #37=VECTOR('',#34,5.);\n\
         #38=VECTOR('',#32,10.);\n\
         #40=AXIS2_PLACEMENT_3D('',#10,#32,#30);\n\
         #41=AXIS2_PLACEMENT_3D('',#13,#32,#30);\n\
         #42=AXIS2_PLACEMENT_3D('',#10,#35,#30);\n\
         #43=AXIS2_PLACEMENT_3D('',#10,#34,#30);\n\
         #44=AXIS2_PLACEMENT_3D('',#10,#33,#31);\n\
         #50=CIRCLE('',#40,5.);\n\
         #51=CIRCLE('',#41,5.);\n\
         #52=TRIMMED_CURVE('',#50,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({FRAC_PI_2})),.T.,.PARAMETER.);\n\
         #53=TRIMMED_CURVE('',#51,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({FRAC_PI_2})),.T.,.PARAMETER.);\n\
         #54=LINE('',#10,#36);\n\
         #55=LINE('',#12,#37);\n\
         #56=LINE('',#13,#36);\n\
         #57=LINE('',#15,#37);\n\
         #58=LINE('',#10,#38);\n\
         #59=LINE('',#11,#38);\n\
         #60=LINE('',#12,#38);\n\
         #70=EDGE_CURVE('',#20,#21,#54,.T.);\n\
         #71=EDGE_CURVE('',#21,#22,#52,.T.);\n\
         #72=EDGE_CURVE('',#22,#20,#55,.T.);\n\
         #73=EDGE_CURVE('',#23,#24,#56,.T.);\n\
         #74=EDGE_CURVE('',#24,#25,#53,.T.);\n\
         #75=EDGE_CURVE('',#25,#23,#57,.T.);\n\
         #76=EDGE_CURVE('',#20,#23,#58,.T.);\n\
         #77=EDGE_CURVE('',#21,#24,#59,.T.);\n\
         #78=EDGE_CURVE('',#22,#25,#60,.T.);\n\
         #80=PLANE('',#42);\n\
         #81=PLANE('',#41);\n\
         #82=PLANE('',#43);\n\
         #83=PLANE('',#44);\n\
         #84=SURFACE_OF_LINEAR_EXTRUSION('',#52,#38);\n\
         #100=ORIENTED_EDGE('',*,*,#72,.F.);\n\
         #101=ORIENTED_EDGE('',*,*,#71,.F.);\n\
         #102=ORIENTED_EDGE('',*,*,#70,.F.);\n\
         #103=EDGE_LOOP('',(#100,#101,#102));\n\
         #104=FACE_OUTER_BOUND('',#103,.T.);\n\
         #105=ADVANCED_FACE('',(#104),#80,.T.);\n\
         #110=ORIENTED_EDGE('',*,*,#73,.T.);\n\
         #111=ORIENTED_EDGE('',*,*,#74,.T.);\n\
         #112=ORIENTED_EDGE('',*,*,#75,.T.);\n\
         #113=EDGE_LOOP('',(#110,#111,#112));\n\
         #114=FACE_OUTER_BOUND('',#113,.T.);\n\
         #115=ADVANCED_FACE('',(#114),#81,.T.);\n\
         #120=ORIENTED_EDGE('',*,*,#70,.T.);\n\
         #121=ORIENTED_EDGE('',*,*,#77,.T.);\n\
         #122=ORIENTED_EDGE('',*,*,#73,.F.);\n\
         #123=ORIENTED_EDGE('',*,*,#76,.F.);\n\
         #124=EDGE_LOOP('',(#120,#121,#122,#123));\n\
         #125=FACE_OUTER_BOUND('',#124,.T.);\n\
         #126=ADVANCED_FACE('',(#125),#82,.T.);\n\
         #130=ORIENTED_EDGE('',*,*,#72,.T.);\n\
         #131=ORIENTED_EDGE('',*,*,#76,.T.);\n\
         #132=ORIENTED_EDGE('',*,*,#75,.F.);\n\
         #133=ORIENTED_EDGE('',*,*,#78,.F.);\n\
         #134=EDGE_LOOP('',(#130,#131,#132,#133));\n\
         #135=FACE_OUTER_BOUND('',#134,.T.);\n\
         #136=ADVANCED_FACE('',(#135),#83,.T.);\n\
         #140=ORIENTED_EDGE('',*,*,#71,.T.);\n\
         #141=ORIENTED_EDGE('',*,*,#78,.T.);\n\
         #142=ORIENTED_EDGE('',*,*,#74,.F.);\n\
         #143=ORIENTED_EDGE('',*,*,#77,.F.);\n\
         #144=EDGE_LOOP('',(#140,#141,#142,#143));\n\
         #145=FACE_OUTER_BOUND('',#144,.T.);\n\
         #146=ADVANCED_FACE('',(#145),#84,.T.);\n\
         #150=CLOSED_SHELL('',(#105,#115,#126,#136,#146));\n\
         #151=MANIFOLD_SOLID_BREP('trimmed_extrusion_wedge',#150);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("trimmed_extrusion_gen")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "trimmed_curve_extrusion_generator",
        trim_gen_solid,
        DirtyExpectation::solid(62.5 * PI, 1e-4),
    )?;
    // Negative 10: Disconnected COMPOSITE_CURVE with 5.0 mm gap (must refuse!)
    let neg_comp_gap = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=CARTESIAN_POINT('',(15.,0.,0.));\n\
         #13=CARTESIAN_POINT('',(25.,0.,0.));\n\
         #14=POLYLINE('',(#10,#11));\n\
         #15=POLYLINE('',(#12,#13));\n\
         #16=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#14);\n\
         #17=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#15);\n\
         #18=COMPOSITE_CURVE('',(#16,#17),.F.);\n\
         #19=GEOMETRIC_CURVE_SET('',(#18));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_composite_gap")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_disconnected_composite_curve",
        neg_comp_gap,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    // Negative 11: OFFSET_CURVE_3D tangent parallel to ref_direction (degenerate cross product)
    let neg_offset_par = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(1.,0.,0.));\n\
         #12=VECTOR('',#11,10.);\n\
         #13=LINE('',#10,#12);\n\
         #14=OFFSET_CURVE_3D('',#13,2.0,.F.,#11);\n\
         #15=GEOMETRIC_CURVE_SET('',(#14));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_offset_parallel")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_offset_curve_parallel_ref_dir",
        neg_offset_par,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

fn wrap_first_line_edge_in_trimmed_curve(step: &str) -> String {
    // Locate first EDGE_CURVE referencing a LINE entity and wrap its LINE in a TRIMMED_CURVE
    // bounded by the edge's own start & end CARTESIAN_POINTs.
    let mut line_ids = std::collections::BTreeSet::new();
    let mut vertex_to_pt = std::collections::BTreeMap::new();
    for line in step.lines() {
        if let Some((lhs, rhs)) = line.split_once('=') {
            let id = lhs.trim().trim_start_matches('#');
            if rhs.starts_with("LINE(") {
                line_ids.insert(id.to_owned());
            } else if let Some(inner) = rhs.strip_prefix("VERTEX_POINT('',#")
                && let Some(pid) = inner.strip_suffix(");")
            {
                vertex_to_pt.insert(id.to_owned(), pid.to_owned());
            }
        }
    }
    let mut out = String::with_capacity(step.len() + 128);
    let mut injected: Option<String> = None;
    for line in step.lines() {
        if injected.is_none() && line.contains("=EDGE_CURVE('',#") {
            let parts: Vec<&str> = line
                .split('(')
                .nth(1)
                .and_then(|s| s.strip_suffix(");"))
                .unwrap_or("")
                .split(',')
                .collect();
            if parts.len() == 5 {
                let v0 = parts[1].trim().trim_start_matches('#');
                let v1 = parts[2].trim().trim_start_matches('#');
                let cid = parts[3].trim().trim_start_matches('#');
                if line_ids.contains(cid)
                    && let (Some(p0), Some(p1)) = (vertex_to_pt.get(v0), vertex_to_pt.get(v1))
                {
                    let sense = parts[4].trim();
                    let trim_line = format!(
                        "#99901=TRIMMED_CURVE('',#{cid},(#{p0}),(#{p1}),{sense},.CARTESIAN.);"
                    );
                    injected = Some(trim_line);
                    let replaced = line.replace(&format!(",#{cid},"), ",#99901,");
                    // With TRIMMED_CURVE already carrying sense, set EDGE_CURVE same_sense=.T.
                    let replaced = replaced
                        .strip_suffix(",.F.);")
                        .map(|p| format!("{p},.T.);"))
                        .unwrap_or(replaced);
                    out.push_str(&replaced);
                    out.push('\n');
                    continue;
                }
            }
        }
        if line == "ENDSEC;"
            && let Some(ref trim_line) = injected
        {
            out.push_str(trim_line);
            out.push('\n');
            injected = None;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

// =================================================================================================
// Category 9: Rational NURBS, torus, revolution, linear-extrusion surfaces (11 cases)
// =================================================================================================
