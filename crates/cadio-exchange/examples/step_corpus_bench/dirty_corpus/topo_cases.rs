use super::*;

pub(super) fn gen_cat01_sliver_micro(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::SliverMicro;
    for (idx, (w, h, d, sw)) in [
        (20.0, 10.0, 10.0, 5e-4),
        (30.0, 15.0, 12.0, 1e-3),
        (16.0, 16.0, 8.0, 2e-3),
    ]
    .into_iter()
    .enumerate()
    {
        let base_step = to_step_mm(&box_body(w, h, d))?;
        let step = append_sliver_face_to_step(&base_step, w * 0.5, h * 0.5, -d * 0.5, d * 0.5, sw);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("sliver_box_{:02}", idx + 1),
            step,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(w * h * d),
                vol_tol_rel: 1e-2,
                expect_pre_open: true,
                expect_pre_inverted: false,
                expect_pre_sliver: true,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: false,
            },
        )?;
    }
    for (idx, (w, h, d, ml)) in [
        (20.0, 10.0, 10.0, 2e-7),
        (24.0, 12.0, 8.0, 4e-7),
        (14.0, 14.0, 14.0, 6e-7),
    ]
    .into_iter()
    .enumerate()
    {
        let base_step = to_step_mm(&box_body(w, h, d))?;
        let step = inject_step_micro_edge(&base_step, ml);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("micro_edge_box_{:02}", idx + 1),
            step,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(w * h * d),
                vol_tol_rel: 1e-2,
                expect_pre_open: false,
                expect_pre_inverted: false,
                expect_pre_sliver: false,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: true,
            },
        )?;
    }
    for (idx, (sides, rad, h)) in [(3usize, 8.0, 10.0), (5, 9.0, 12.0), (6, 10.0, 8.0)]
        .into_iter()
        .enumerate()
    {
        let base = regular_polygon_body(sides, rad, h);
        let expected_v = mass::volume(&base);
        let step =
            append_sliver_face_to_step(&to_step_mm(&base)?, rad, 0.0, -h * 0.5, h * 0.5, 1e-3);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("sliver_prism_{:02}", idx + 1),
            step,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(expected_v),
                vol_tol_rel: 1e-2,
                expect_pre_open: true,
                expect_pre_inverted: false,
                expect_pre_sliver: true,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: false,
            },
        )?;
    }
    // Negative 10: degenerate zero-length TRIMMED_CURVE on LINE
    let neg_zero_line = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(1.,0.,0.));\n\
         #12=VECTOR('',#11,1.);\n\
         #13=LINE('',#10,#12);\n\
         #14=TRIMMED_CURVE('',#13,(PARAMETER_VALUE(5.)),(PARAMETER_VALUE(5.)),.T.,.PARAMETER.);\n\
         #15=GEOMETRIC_CURVE_SET('',(#14));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_zero_len_trim")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_zero_length_trimmed_line",
        neg_zero_line,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    // Negative 11: zero-radius cylindrical surface
    let neg_zero_cyl = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=CYLINDRICAL_SURFACE('',#13,0.);\n\
         #15=ADVANCED_FACE('',(),#14,.T.);\n\
         #16=CLOSED_SHELL('',(#15));\n\
         #17=MANIFOLD_SOLID_BREP('',#16);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_zero_cyl")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_zero_radius_cylinder",
        neg_zero_cyl,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 2: Unsewn open shells with gap tolerances (11 cases: 9 recoverable, 2 negative)
// =================================================================================================
pub(super) fn gen_cat02_open_gaps(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::OpenGaps;
    for (idx, (w, h, d, gap)) in [
        (20.0, 10.0, 10.0, 1e-5),
        (15.0, 15.0, 15.0, 1e-4),
        (25.0, 12.0, 8.0, 1e-3),
        (18.0, 9.0, 6.0, 5e-3),
        (30.0, 20.0, 10.0, 1.5e-2),
    ]
    .into_iter()
    .enumerate()
    {
        let base_step = to_step_mm(&box_body(w, h, d))?;
        let step = shift_first_face_in_step(&base_step, Vector3::new(0.0, 0.0, gap));
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("open_box_gap_{:02}", idx + 1),
            step,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(w * h * d),
                vol_tol_rel: 2e-2,
                expect_pre_open: true,
                expect_pre_inverted: false,
                expect_pre_sliver: false,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: false,
            },
        )?;
    }
    for (idx, (r, h, gap)) in [(5.0, 10.0, 5e-4), (8.0, 14.0, 2e-3)]
        .into_iter()
        .enumerate()
    {
        let base = cyl_body(r, h);
        let expected_v = PI * r * r * h;
        let step = shift_first_face_in_step(&to_step_mm(&base)?, Vector3::new(0.0, 0.0, gap));
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("open_cyl_gap_{:02}", idx + 1),
            step,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(expected_v),
                vol_tol_rel: 2e-2,
                expect_pre_open: true,
                expect_pre_inverted: false,
                expect_pre_sliver: false,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: false,
            },
        )?;
    }
    for (idx, (sides, rad, h, gap)) in [(3usize, 8.0, 10.0, 1e-3), (6, 9.0, 12.0, 5e-3)]
        .into_iter()
        .enumerate()
    {
        let base = regular_polygon_body(sides, rad, h);
        let expected_v = mass::volume(&base);
        let step = shift_first_face_in_step(&to_step_mm(&base)?, Vector3::new(0.0, 0.0, gap));
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("open_prism_gap_{:02}", idx + 1),
            step,
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(expected_v),
                vol_tol_rel: 2e-2,
                expect_pre_open: true,
                expect_pre_inverted: false,
                expect_pre_sliver: false,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: false,
            },
        )?;
    }
    // Negative 10: macroscopic 2.5 mm gap exceeding industrial sew_tolerance (0.05 mm)
    let macro_gap_step = shift_first_face_in_step(
        &to_step_mm(&box_body(20.0, 10.0, 10.0))?,
        Vector3::new(0.0, 0.0, 2.5),
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_macroscopic_gap_2p5mm",
        macro_gap_step,
        DirtyExpectation::UnrecoverableOpenShell {
            min_surviving_faces: 6,
        },
    )?;
    // Negative 11: missing top face (5-face open shell)
    let missing_face_step =
        drop_last_face_from_step_shell(&to_step_mm(&box_body(20.0, 10.0, 10.0))?);
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_missing_face_box",
        missing_face_step,
        DirtyExpectation::UnrecoverableOpenShell {
            min_surviving_faces: 5,
        },
    )?;
    Ok(())
}

// =================================================================================================
// Category 3: Inverted face/shell orientations (11 cases: 9 recoverable, 2 negative)
// =================================================================================================
pub(super) fn gen_cat03_inverted_orient(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::InvertedOrient;
    for (idx, (w, h, d, flips)) in [
        (20.0, 10.0, 10.0, vec![0usize]),
        (16.0, 12.0, 8.0, vec![0, 2]),
        (24.0, 14.0, 10.0, vec![1, 3, 5]),
    ]
    .into_iter()
    .enumerate()
    {
        let raw = to_step_mm(&box_body(w, h, d))?;
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("flipped_faces_box_{:02}", idx + 1),
            flip_step_advanced_faces(&raw, &flips),
            DirtyExpectation::RecoverableSolid {
                expected_vol: Some(w * h * d),
                vol_tol_rel: 1e-2,
                expect_pre_open: false,
                expect_pre_inverted: true,
                expect_pre_sliver: false,
                expect_pre_missing_pcurves: false,
                expect_pre_degenerate: false,
            },
        )?;
    }
    // 04: Entire box turned inside-out (all 6 faces flipped)
    let raw_box = to_step_mm(&box_body(20.0, 10.0, 10.0))?;
    emit_case(
        out_dir,
        cases,
        cat,
        "inside_out_box",
        flip_step_advanced_faces(&raw_box, &[0, 1, 2, 3, 4, 5]),
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(2000.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: true,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        },
    )?;
    // 05: Entire cylinder turned inside-out
    let cyl = cyl_body(6.0, 12.0);
    let raw_cyl = to_step_mm(&cyl)?;
    let cyl_faces: Vec<usize> = (0..cyl.face_count()).collect();
    emit_case(
        out_dir,
        cases,
        cat,
        "inside_out_cylinder",
        flip_step_advanced_faces(&raw_cyl, &cyl_faces),
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(PI * 36.0 * 12.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: true,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        },
    )?;
    // 06..07: FACE_OUTER_BOUND orientation flipped .F.
    let raw_b2 = to_step_mm(&box_body(18.0, 12.0, 9.0))?;
    emit_case(
        out_dir,
        cases,
        cat,
        "flipped_bound_box_01",
        flip_step_face_bounds(&raw_b2, &[0]),
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(18.0 * 12.0 * 9.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: true,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        },
    )?;
    let tri = regular_polygon_body(3, 8.0, 10.0);
    let tri_v = mass::volume(&tri);
    let raw_tri = to_step_mm(&tri)?;
    emit_case(
        out_dir,
        cases,
        cat,
        "flipped_bound_tri_prism",
        flip_step_face_bounds(&raw_tri, &[0, 1]),
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(tri_v),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: true,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        },
    )?;
    // 08..09: Mixed flipped faces + detached small gap
    let raw_gb = shift_first_face_in_step(
        &to_step_mm(&box_body(22.0, 10.0, 8.0))?,
        Vector3::new(0.0, 0.0, 1e-3),
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "flipped_and_gapped_box",
        flip_step_advanced_faces(&flip_step_face_bounds(&raw_gb, &[1]), &[3]),
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(22.0 * 10.0 * 8.0),
            vol_tol_rel: 2e-2,
            expect_pre_open: true,
            expect_pre_inverted: true,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        },
    )?;
    let hex = regular_polygon_body(6, 7.0, 10.0);
    let hex_v = mass::volume(&hex);
    let raw_hex = to_step_mm(&hex)?;
    emit_case(
        out_dir,
        cases,
        cat,
        "flipped_hex_prism",
        flip_step_advanced_faces(&raw_hex, &[0, 2, 4]),
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(hex_v),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: true,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: false,
            expect_pre_degenerate: false,
        },
    )?;
    // Negative 10: inverted 5-face open shell
    let raw_open = drop_last_face_from_step_shell(&to_step_mm(&box_body(16.0, 10.0, 8.0))?);
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_inverted_open_shell",
        flip_step_advanced_faces(&raw_open, &[0, 2]),
        DirtyExpectation::UnrecoverableOpenShell {
            min_surviving_faces: 5,
        },
    )?;
    // Negative 11: shell referencing missing face id #99999
    let bad_shell = format!(
        "{}#10=CLOSED_SHELL('',(#99999));\n#11=MANIFOLD_SOLID_BREP('',#10);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_missing_face_ref")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_missing_face_reference",
        bad_shell,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 4: Missing & divergent PCURVEs (11 cases: 9 recoverable, 2 negative)
// =================================================================================================
pub(super) fn gen_cat04_pcurves(out_dir: &Path, cases: &mut Vec<DirtyCase>) -> Result<(), String> {
    let cat = DirtyCategory::PCurves;
    // 01..03: Stripped PCurves on box, cylinder, bored plate
    let b1 = strip_all_pcurves(box_body(20.0, 10.0, 10.0));
    emit_case(
        out_dir,
        cases,
        cat,
        "missing_pcurves_box",
        to_step_mm(&b1)?,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(2000.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: true,
            expect_pre_degenerate: false,
        },
    )?;
    let c1 = strip_all_pcurves(cyl_body(6.0, 14.0));
    emit_case(
        out_dir,
        cases,
        cat,
        "missing_pcurves_cylinder",
        to_step_mm(&c1)?,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(PI * 36.0 * 14.0),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: true,
            expect_pre_degenerate: false,
        },
    )?;
    let bored = strip_all_pcurves(
        cadio_kernel::cut_through_hole(
            &box_body(20.0, 12.0, 8.0),
            cadio_kernel::Hole {
                centre_x: 0.0,
                centre_y: 0.0,
                radius: 3.0,
            },
        )
        .expect("bored"),
    );
    let bored_v = 20.0 * 12.0 * 8.0 - PI * 9.0 * 8.0;
    emit_case(
        out_dir,
        cases,
        cat,
        "missing_pcurves_bored_plate",
        to_step_mm(&bored)?,
        DirtyExpectation::RecoverableSolid {
            expected_vol: Some(bored_v),
            vol_tol_rel: 1e-2,
            expect_pre_open: false,
            expect_pre_inverted: false,
            expect_pre_sliver: false,
            expect_pre_missing_pcurves: true,
            expect_pre_degenerate: false,
        },
    )?;
    // 04..06: Divergent SURFACE_CURVE PCurves asserting explicit StepImportReport fallback warning
    let mut b_pc = box_body(20.0, 10.0, 10.0);
    cadio_kernel::pcurve::fill_pcurves(&mut b_pc);
    emit_case(
        out_dir,
        cases,
        cat,
        "divergent_pcurves_box",
        corrupt_first_pcurve_points(&to_step_mm(&b_pc)?),
        DirtyExpectation::RecoverableSurfaceCurveFallback {
            expected_vol: 2000.0,
        },
    )?;
    let mut c_pc = cyl_body(5.0, 10.0);
    cadio_kernel::pcurve::fill_pcurves(&mut c_pc);
    emit_case(
        out_dir,
        cases,
        cat,
        "divergent_pcurves_cylinder",
        corrupt_first_pcurve_points(&to_step_mm(&c_pc)?),
        DirtyExpectation::RecoverableSurfaceCurveFallback {
            expected_vol: PI * 25.0 * 10.0,
        },
    )?;
    let mut hex_pc = regular_polygon_body(6, 7.0, 10.0);
    let hex_v = mass::volume(&hex_pc);
    cadio_kernel::pcurve::fill_pcurves(&mut hex_pc);
    emit_case(
        out_dir,
        cases,
        cat,
        "divergent_pcurves_hex_prism",
        corrupt_first_pcurve_points(&to_step_mm(&hex_pc)?),
        DirtyExpectation::RecoverableSurfaceCurveFallback {
            expected_vol: hex_v,
        },
    )?;
    // 07..09: Valid stated PCurves on cylinder, cone, and NURBS-capped plate
    let mut cone_pc = cone_body(6.0, 2.0, 10.0);
    let cone_v = mass::volume(&cone_pc);
    cadio_kernel::pcurve::fill_pcurves(&mut cone_pc);
    emit_case(
        out_dir,
        cases,
        cat,
        "synced_pcurves_frustum",
        to_step_mm(&cone_pc)?,
        DirtyExpectation::solid(cone_v, 1e-2),
    )?;
    let mut sph_pc = sphere_body(7.0);
    cadio_kernel::pcurve::fill_pcurves(&mut sph_pc);
    emit_case(
        out_dir,
        cases,
        cat,
        "synced_pcurves_sphere",
        to_step_mm(&sph_pc)?,
        DirtyExpectation::solid(4.0 / 3.0 * PI * 343.0, 2e-2),
    )?;
    let mut tor_pc = torus_body(10.0, 3.0);
    cadio_kernel::pcurve::fill_pcurves(&mut tor_pc);
    emit_case(
        out_dir,
        cases,
        cat,
        "synced_pcurves_torus",
        to_step_mm(&tor_pc)?,
        DirtyExpectation::solid(2.0 * PI * PI * 10.0 * 9.0, 2e-2),
    )?;
    // Negative 10: cyclic SURFACE_CURVE alias chain
    let neg_cyclic_sc = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(10.,0.,0.));\n\
         #12=VERTEX_POINT('',#10);\n\
         #13=VERTEX_POINT('',#11);\n\
         #14=SURFACE_CURVE('',#15,(),.PCURVE_S1.);\n\
         #15=SURFACE_CURVE('',#14,(),.PCURVE_S1.);\n\
         #16=EDGE_CURVE('',#12,#13,#14,.T.);\n\
         #17=ORIENTED_EDGE('',*,*,#16,.T.);\n\
         #18=EDGE_LOOP('',(#17));\n\
         #19=FACE_OUTER_BOUND('',#18,.T.);\n\
         #20=DIRECTION('',(0.,0.,1.));\n\
         #21=DIRECTION('',(1.,0.,0.));\n\
         #22=AXIS2_PLACEMENT_3D('',#10,#20,#21);\n\
         #23=PLANE('',#22);\n\
         #24=ADVANCED_FACE('',(#19),#23,.T.);\n\
         #25=CLOSED_SHELL('',(#24));\n\
         #26=MANIFOLD_SOLID_BREP('',#25);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_cyclic_sc")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_cyclic_surface_curve",
        neg_cyclic_sc,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    // Negative 11: B_SPLINE_CURVE_WITH_KNOTS multiplicity/knot length mismatch
    let neg_bad_spline = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=CARTESIAN_POINT('',(5.,0.,0.));\n\
         #12=B_SPLINE_CURVE_WITH_KNOTS('',1,(#10,#11),.UNSPECIFIED.,.F.,.F.,(2,2,1),(0.,1.),.UNSPECIFIED.);\n\
         #13=GEOMETRIC_CURVE_SET('',(#12));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_bad_bspline_knots")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_malformed_bspline_knots",
        neg_bad_spline,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 5: Degenerate poles (sphere, cone, torus, revolution) (11 cases)
// =================================================================================================
pub(super) fn gen_cat05_degenerate_poles(
    out_dir: &Path,
    cases: &mut Vec<DirtyCase>,
) -> Result<(), String> {
    let cat = DirtyCategory::DegeneratePoles;
    for (idx, r) in [5.0, 8.0, 12.0].into_iter().enumerate() {
        let s = sphere_body(r);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("sphere_pole_{:02}", idx + 1),
            to_step_mm(&s)?,
            DirtyExpectation::solid(4.0 / 3.0 * PI * r.powi(3), 2e-2),
        )?;
    }
    for (idx, (rb, h)) in [(4.0, 10.0), (6.0, 12.0)].into_iter().enumerate() {
        let c = cone_body(rb, 0.0, h);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("cone_apex_pole_{:02}", idx + 1),
            to_step_mm(&c)?,
            DirtyExpectation::solid(PI * rb * rb * h / 3.0, 2e-2),
        )?;
    }
    for (idx, (rb, rt, h)) in [(6.0, 2.0, 8.0), (5.0, 1.0, 10.0)].into_iter().enumerate() {
        let f = cone_body(rb, rt, h);
        let expected_v = PI * h / 3.0 * (rb * rb + rb * rt + rt * rt);
        emit_case(
            out_dir,
            cases,
            cat,
            &format!("cone_frustum_{:02}", idx + 1),
            to_step_mm(&f)?,
            DirtyExpectation::solid(expected_v, 2e-2),
        )?;
    }
    // 08: Revolved bi-cone (double apex poles!)
    let bicone = revolve(
        &Profile::polyline(&[
            Point2::new(0.0, 0.0),
            Point2::new(5.0, 5.0),
            Point2::new(0.0, 10.0),
        ])
        .expect("bicone profile"),
        plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("bicone");
    emit_case(
        out_dir,
        cases,
        cat,
        "double_apex_bicone",
        to_step_mm(&bicone)?,
        DirtyExpectation::solid(PI * 25.0 * 10.0 / 3.0, 2e-2),
    )?;
    // 09: Torus
    let tor = torus_body(9.0, 2.5);
    emit_case(
        out_dir,
        cases,
        cat,
        "torus_closed",
        to_step_mm(&tor)?,
        DirtyExpectation::solid(2.0 * PI * PI * 9.0 * 6.25, 2e-2),
    )?;
    // Negative 10: zero-radius sphere
    let neg_zero_sphere = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=SPHERICAL_SURFACE('',#13,0.);\n\
         #15=ADVANCED_FACE('',(),#14,.T.);\n\
         #16=CLOSED_SHELL('',(#15));\n\
         #17=MANIFOLD_SOLID_BREP('',#16);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_zero_sphere")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_zero_radius_sphere",
        neg_zero_sphere,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    // Negative 11: zero semi-angle cone
    let neg_zero_cone = format!(
        "{}#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=CONICAL_SURFACE('',#13,5.,0.);\n\
         #15=ADVANCED_FACE('',(),#14,.T.);\n\
         #16=CLOSED_SHELL('',(#15));\n\
         #17=MANIFOLD_SOLID_BREP('',#16);\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        step_header_mm("neg_zero_cone")
    );
    emit_case(
        out_dir,
        cases,
        cat,
        "neg_zero_angle_cone",
        neg_zero_cone,
        DirtyExpectation::UnrecoverableRefusal,
    )?;
    Ok(())
}

// =================================================================================================
// Category 6: Split periodic seams (cylinder, cone, torus, rotated seams) (11 cases)
// =================================================================================================
