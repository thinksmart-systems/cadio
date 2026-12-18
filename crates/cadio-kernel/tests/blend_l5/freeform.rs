use super::*;

#[test]
fn g2_curvature_continuous_fillet_matches_normals_curvatures_and_differs_from_g1() {
    let body = box_body(10.0, 10.0, 10.0);
    let e = edge_between(
        &body,
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, 5.0),
    );
    let tol = Tolerance::default();
    let res_g1 = fillet_edges_variable_with_continuity(
        &body,
        &[e],
        RadiusLaw::Constant(1.5),
        BlendContinuity::G1Circular,
        tol,
    )
    .expect("G1 blend");
    let res_g2 = fillet_edges_g2(&body, &[e], 1.5, tol).expect("G2 blend");

    validate::validate(&res_g2.body).expect("valid G2 body");
    let mesh_g2 = tessellate::tessellate(&res_g2.body, tol).expect("G2 mesh");
    assert!(tessellate::is_closed(&mesh_g2), "G2 mesh must be closed");

    let vol_g1 = mass::volume(&res_g1.body);
    let vol_g2 = mass::volume(&res_g2.body);
    assert!(
        (vol_g1 - vol_g2).abs() > 1e-2,
        "G2 volume ({vol_g2}) must differ from G1 volume ({vol_g1})"
    );

    // Check degree-5 cross-section and zero normal curvature at rail boundaries (matching flat planes)
    let g2_nurbs = res_g2
        .body
        .surfaces
        .iter()
        .filter_map(|s| match s {
            SurfaceDef::Nurbs(n) if n.degree_v == 5 => Some(n),
            _ => None,
        })
        .next()
        .expect("G2 degree-5 NURBS ribbon surface");

    let d2_v0 = nurbs_ops::evaluate_surface_d2(g2_nurbs, 0.5, 0.0);
    let d2_v1 = nurbs_ops::evaluate_surface_d2(g2_nurbs, 0.5, 1.0);
    let k_v0 = (d2_v0.dvv.dot(d2_v0.normal)).abs() / d2_v0.dv.length().powi(2).max(1e-12);
    let k_v1 = (d2_v1.dvv.dot(d2_v1.normal)).abs() / d2_v1.dv.length().powi(2).max(1e-12);
    assert!(
        k_v0 < 1e-6,
        "G2 rail v=0 normal curvature {k_v0} must match plane (0)"
    );
    assert!(
        k_v1 < 1e-6,
        "G2 rail v=1 normal curvature {k_v1} must match plane (0)"
    );

    // Also verify variable-radius G2 blend
    let res_var_g2 = fillet_edges_variable_with_continuity(
        &body,
        &[e],
        RadiusLaw::Smooth {
            start: 0.8,
            end: 2.0,
        },
        BlendContinuity::G2Curvature,
        tol,
    )
    .expect("variable G2 blend");
    validate::validate(&res_var_g2.body).expect("valid variable G2 body");
    let mesh_var_g2 = tessellate::tessellate(&res_var_g2.body, tol).expect("var G2 mesh");
    assert!(
        tessellate::is_closed(&mesh_var_g2),
        "variable G2 mesh closed"
    );
}

#[test]
fn nurbs_nurbs_multi_edge_variable_and_chordal_blend_closes_with_pcurves() {
    let (body, chain) = curved_nurbs_chain_solid();
    let tol = Tolerance::default();

    let res_var = fillet_edges_variable(
        &body,
        &chain,
        RadiusLaw::Linear {
            start: 0.5,
            end: 1.0,
        },
        tol,
    )
    .expect("NURBS-NURBS variable multi-edge chain");
    validate::validate(&res_var.body).expect("valid NURBS-NURBS variable body");
    let mesh_var = tessellate::tessellate(&res_var.body, tol).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_var),
        "NURBS-NURBS variable mesh closed"
    );

    // Verify every coedge has a valid synchronized PCurve
    for f in res_var.body.shells.iter().flat_map(|s| &s.faces) {
        let surf = res_var.body.surface(f.surface).expect("surface");
        for c in f.loops.iter().flat_map(|l| &l.coedges) {
            let pc = c.pcurve.as_ref().expect("synchronized PCurve present");
            let e = res_var.body.edge(c.edge).expect("edge");
            let cv = res_var.body.curve(e.curve).expect("curve");
            assert!(
                pcurve::agrees(surf, cv, pc, tol.linear() * 128.0),
                "PCurve disagrees on Face({}) Edge({})",
                f.id.value(),
                c.edge.value()
            );
        }
    }

    let res_chord = fillet_edges_chordal(&body, &chain, 1.0, tol)
        .expect("NURBS-NURBS chordal multi-edge chain");
    validate::validate(&res_chord.body).expect("valid NURBS-NURBS chordal body");
    let mesh_chord = tessellate::tessellate(&res_chord.body, tol).expect("chord mesh");
    assert!(
        tessellate::is_closed(&mesh_chord),
        "NURBS-NURBS chordal mesh closed"
    );
}

#[test]
fn four_edge_converging_vertex_setback_closes_watertight() {
    let (body, apex) = pyramid_body();
    let tol = Tolerance::default();
    let res = fillet_vertex_setback(&body, apex, 0.5, 1.5, tol)
        .expect("4-edge converging vertex setback");
    validate::validate(&res.body).expect("valid 4-edge setback body");
    let mesh = tessellate::tessellate(&res.body, tol).expect("setback mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "4-edge setback mesh must be closed"
    );
    // 1 base + 4 trimmed sides + 4 ribbons + 8 (2N) corner patches = 17 faces
    assert_eq!(res.body.shells[0].faces.len(), 17);
}

#[test]
fn narrow_face_overflow_rollover_and_absorption_refusal() {
    let tol = Tolerance::default();
    // Narrow box 2.0 x 10.0 x 10.0
    let body = box_body(2.0, 10.0, 10.0);
    let e_blend = edge_between(
        &body,
        corner(&body, 1.0, -5.0, 5.0),
        corner(&body, 1.0, 5.0, 5.0),
    );
    let e_keep = edge_between(
        &body,
        corner(&body, -1.0, -5.0, 5.0),
        corner(&body, -1.0, 5.0, 5.0),
    );

    // 1. Without keep-edge / rollover path, radius 2.5 overflows and absorbs the narrow top face (width 2.0)
    let err_no_keep = fillet_edges_with_overflow(
        &body,
        &[e_blend],
        &[],
        2.5,
        OverflowMode::TrimAtKeepEdge,
        tol,
    )
    .unwrap_err();
    assert!(
        matches!(
            err_no_keep,
            KernelError::Unsupported {
                capability: Capability::FilletFourEdges,
                ..
            }
        ),
        "{err_no_keep}"
    );
    assert!(err_no_keep.to_string().contains("Face("), "{err_no_keep}");

    // 2. With keep-edge and RollOverKeepEdge, rolls over cleanly onto the side face
    let res_roll = fillet_edges_with_overflow(
        &body,
        &[e_blend],
        &[e_keep],
        2.5,
        OverflowMode::RollOverKeepEdge,
        tol,
    )
    .expect("RollOverKeepEdge succeeds");
    validate::validate(&res_roll.body).expect("valid rollover");
    let mesh_roll = tessellate::tessellate(&res_roll.body, tol).expect("roll mesh");
    assert!(tessellate::is_closed(&mesh_roll));

    // 3. Double-narrow box 2.0 x 10.0 x 1.0: RollOverKeepEdge overflows adj_face too and names absorbed Face(id)
    let thin = box_body(2.0, 10.0, 1.0);
    let e_b2 = edge_between(
        &thin,
        corner(&thin, 1.0, -5.0, 0.5),
        corner(&thin, 1.0, 5.0, 0.5),
    );
    let e_k2 = edge_between(
        &thin,
        corner(&thin, -1.0, -5.0, 0.5),
        corner(&thin, -1.0, 5.0, 0.5),
    );
    let err_absorb = fillet_edges_with_overflow(
        &thin,
        &[e_b2],
        &[e_k2],
        2.5,
        OverflowMode::RollOverKeepEdge,
        tol,
    )
    .unwrap_err();
    assert!(
        matches!(
            err_absorb,
            KernelError::Unsupported {
                capability: Capability::FilletFourEdges,
                ..
            }
        ),
        "{err_absorb}"
    );
    assert!(err_absorb.to_string().contains("Face("), "{err_absorb}");
}

#[test]
fn l5_freeform_blends_determinism() {
    let tol = Tolerance::default();
    let body = box_body(10.0, 10.0, 10.0);
    let e = edge_between(
        &body,
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, 5.0),
    );
    let a = fillet_edges_g2(&body, &[e], 1.2, tol).expect("g2 a");
    let b = fillet_edges_g2(&body, &[e], 1.2, tol).expect("g2 b");
    assert_eq!(a.body.shells[0].faces.len(), b.body.shells[0].faces.len());
    assert_eq!(a.body.edges.len(), b.body.edges.len());
    assert!((mass::volume(&a.body) - mass::volume(&b.body)).abs() < 1e-12);

    let (pyr, apex) = pyramid_body();
    let s1 = fillet_vertex_setback(&pyr, apex, 0.5, 1.5, tol).expect("setback 1");
    let s2 = fillet_vertex_setback(&pyr, apex, 0.5, 1.5, tol).expect("setback 2");
    assert_eq!(s1.body.shells[0].faces.len(), s2.body.shells[0].faces.len());
    assert_eq!(s1.body.edges.len(), s2.body.edges.len());
    assert!((mass::volume(&s1.body) - mass::volume(&s2.body)).abs() < 1e-12);
}

#[test]
fn fillet_edge_on_holed_cap_preserves_closed_inner_hole_loop() {
    let tol = Tolerance::default();
    let plate = box_body(20.0, 10.0, 10.0);
    let mut bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 3.0)).expect("bore");
    bored.sweep = None;

    // Replace top +Z planar cap with a bilinear NURBS cap to mirror a holed B-spline cap solid.
    let top_idx = bored.shells[0]
        .faces
        .iter()
        .position(|f| {
            matches!(
                bored.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
            )
        })
        .expect("top face");
    let nurbs = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(-10.0, -5.0, 5.0), Point3::new(-10.0, 5.0, 5.0)],
            vec![Point3::new(10.0, -5.0, 5.0), Point3::new(10.0, 5.0, 5.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("bilinear nurbs");
    let surf_id = bored.shells[0].faces[top_idx].surface;
    bored.surfaces[surf_id.0] = SurfaceDef::Nurbs(Box::new(nurbs));
    bored.shells[0].faces[top_idx].sense = Sense::Forward;
    bored.shells[0].faces[top_idx].domain = None;
    for l in &mut bored.shells[0].faces[top_idx].loops {
        for c in &mut l.coedges {
            c.pcurve = None;
        }
    }
    validate::validate(&bored).expect("bored bspline cap valid");

    // Fillet a bottom edge on the holed planar cap: inner circular hole loop must be preserved.
    let e_bot = edge_between(
        &bored,
        corner(&bored, -10.0, -5.0, -5.0),
        corner(&bored, 10.0, -5.0, -5.0),
    );
    let res = fillet_edges(&bored, &[e_bot], 1.0, tol).expect("fillet on holed planar cap");
    validate::validate(&res.body).expect("valid topology after fillet");
    let mesh = tessellate::tessellate(&res.body, tol).expect("tessellate");
    assert!(
        tessellate::is_closed(&mesh),
        "filleted holed solid is closed"
    );
    let expected_vol = 2000.0
        - std::f64::consts::PI * 9.0 * 10.0
        - 20.0 * 1.0 * (1.0 - std::f64::consts::PI / 4.0);
    let actual_vol = mass::volume(&res.body);
    assert!(
        (actual_vol - expected_vol).abs() < 5e-3,
        "volume {actual_vol} vs {expected_vol}"
    );
}

#[test]
fn fillet_straight_edge_at_tangent_cylinder_seam_and_refuse_transverse_curved_end() {
    // 1. Independent rounded-corner block: fillet top-left edge (r1 = 3.0) to produce a G1 tangent
    //    cylinder face along x = -10, then fillet the vertical front-left edge (r2 = 0.5) which
    //    terminates against that tangent cylinder face.
    let base = box_body(20.0, 12.0, 16.0);
    let e_top_left = edge_between(
        &base,
        corner(&base, -10.0, -6.0, 8.0),
        corner(&base, -10.0, 6.0, 8.0),
    );
    let mut rounded = fillet_edges(&base, &[e_top_left], 3.0, Tolerance::default())
        .expect("initial corner fillet")
        .body;
    // Mirror STEP-imported bodies where body.tolerance is coarser than vertex/edge tolerances.
    rounded.tolerance = Tolerance::for_scale(20.0);
    validate::validate(&rounded).expect("rounded body valid");

    let e_vert = edge_between(
        &rounded,
        corner(&rounded, -10.0, -6.0, -8.0),
        corner(&rounded, -10.0, -6.0, 5.0),
    );
    let res = fillet_edges(&rounded, &[e_vert], 0.5, rounded.tolerance)
        .expect("fillet edge meeting tangent cylinder");
    validate::validate(&res.body).expect("valid topology after tangent-cap fillet");
    let mesh = tessellate::tessellate(&res.body, res.body.tolerance).expect("tessellate");
    assert!(
        tessellate::is_closed(&mesh),
        "tangent-cap filleted solid must tessellate watertightly"
    );
    let expected_vol = 20.0 * 12.0 * 16.0
        - 12.0 * 9.0 * (1.0 - std::f64::consts::PI / 4.0)
        - 13.0 * 0.25 * (1.0 - std::f64::consts::PI / 4.0);
    let actual_vol = mass::volume(&res.body);
    assert!(
        (actual_vol - expected_vol).abs() < 1e-2,
        "volume {actual_vol} vs {expected_vol}"
    );

    // 2. Genuine refusal contract: a vertical edge ending transversely against a non-tangent
    //    curved cap (e.g. a NURBS cap) must still be refused with "is not a plane".
    let mut capped = box_body(10.0, 10.0, 10.0);
    let top_idx = capped.shells[0]
        .faces
        .iter()
        .position(|f| {
            matches!(
                capped.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
            )
        })
        .expect("top face");
    let nurbs = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(-5.0, -5.0, 5.0), Point3::new(-5.0, 5.0, 5.0)],
            vec![Point3::new(5.0, -5.0, 5.0), Point3::new(5.0, 5.0, 5.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("nurbs");
    let s_id = capped.shells[0].faces[top_idx].surface;
    capped.surfaces[s_id.0] = SurfaceDef::Nurbs(Box::new(nurbs));
    let e_transverse_end = edge_between(
        &capped,
        corner(&capped, 5.0, -5.0, -5.0),
        corner(&capped, 5.0, -5.0, 5.0),
    );
    let err = fillet_edges(&capped, &[e_transverse_end], 0.5, Tolerance::default()).unwrap_err();
    assert!(
        matches!(
            err,
            KernelError::Unsupported {
                capability: Capability::FilletFourEdges,
                ..
            }
        ),
        "{err}"
    );
    assert!(err.to_string().contains("is not a plane"), "{err}");
}
