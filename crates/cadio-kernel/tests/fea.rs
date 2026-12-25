//! Closed-form analytical validation, convergence, K0 determinism, and typed refusal tests
//! for `cadio_kernel::fea::solve_static_stress`.

#![allow(clippy::expect_used)]

use cadio_kernel::{
    EARLY_WARNING_DISCLAIMER, FaceLoad, FeaError, FeaMaterial, FeaMeshConfig, FeaRequest,
    FeaResult, Hole, Limit, cut_through_hole, extrude, solve_static_stress,
};
use cadio_model::{Body, BodyKind, FaceId, Point2, Profile, SurfaceDef, Tolerance, Vector3};

/// Build an axis-aligned rectangular prism `[-lx/2, lx/2] x [-ly/2, ly/2] x [-lz/2, lz/2]`.
fn make_prism(lx: f64, ly: f64, lz: f64) -> Body {
    let profile = Profile::rectangle(lx, ly);
    extrude(
        &profile,
        Limit::offset(0.5 * lz),
        Limit::offset(0.5 * lz),
        Tolerance::default(),
    )
    .expect("prism extrudes cleanly")
}

/// Find the planar face whose outward normal aligns with `dir`.
fn face_by_normal(body: &Body, dir: Vector3) -> FaceId {
    let target = dir.normalized().expect("non-zero direction");
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) {
                let outward = *normal * face.sense.sign();
                if outward.dot(target) > 0.999 {
                    return face.face_id();
                }
            }
        }
    }
    panic!("no planar face aligned with {dir:?}");
}

/// Assert K0 bit-identical determinism between two FEA results.
fn assert_bit_identical(a: &FeaResult, b: &FeaResult) {
    assert_eq!(a.early_warning_only, b.early_warning_only);
    assert_eq!(a.disclaimer, b.disclaimer);
    assert_eq!(
        a.peak_von_mises_mpa.to_bits(),
        b.peak_von_mises_mpa.to_bits()
    );
    assert_eq!(
        a.peak_element_von_mises_mpa.to_bits(),
        b.peak_element_von_mises_mpa.to_bits()
    );
    assert_eq!(
        a.max_displacement_mm.to_bits(),
        b.max_displacement_mm.to_bits()
    );
    assert_eq!(a.safety_factor.to_bits(), b.safety_factor.to_bits());
    assert_eq!(a.convergence.iterations, b.convergence.iterations);
    assert_eq!(
        a.convergence.relative_residual.to_bits(),
        b.convergence.relative_residual.to_bits()
    );
    assert_eq!(a.mesh_stats.node_count, b.mesh_stats.node_count);
    assert_eq!(a.mesh_stats.element_count, b.mesh_stats.element_count);
    assert_eq!(a.nodes.len(), b.nodes.len());
    for (na, nb) in a.nodes.iter().zip(b.nodes.iter()) {
        assert_eq!(na.position.x.to_bits(), nb.position.x.to_bits());
        assert_eq!(na.position.y.to_bits(), nb.position.y.to_bits());
        assert_eq!(na.position.z.to_bits(), nb.position.z.to_bits());
        assert_eq!(na.displacement.x.to_bits(), nb.displacement.x.to_bits());
        assert_eq!(na.displacement.y.to_bits(), nb.displacement.y.to_bits());
        assert_eq!(na.displacement.z.to_bits(), nb.displacement.z.to_bits());
        assert_eq!(na.von_mises_mpa.to_bits(), nb.von_mises_mpa.to_bits());
    }
    assert_eq!(a.surface_vertices.len(), b.surface_vertices.len());
    assert_eq!(a.surface_triangles, b.surface_triangles);
}

#[test]
fn axial_tension_bar_matches_closed_form_exact_and_is_k0_deterministic() {
    // 100 mm long x 10 mm x 10 mm bar (A = 100 mm^2), F = 10,000 N -> sigma = 100 MPa.
    let (l, b, h) = (100.0, 10.0, 10.0);
    let area = b * h;
    let force_n = 10_000.0;
    let e_mpa = 200_000.0;
    let yield_mpa = 250.0;

    let body = make_prism(l, b, h);
    let fixed_face = face_by_normal(&body, Vector3::new(-1.0, 0.0, 0.0));
    let load_face = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));

    let expected_elongation = force_n * l / (e_mpa * area); // 0.05 mm
    let expected_stress = force_n / area; // 100.0 MPa
    let expected_sf = yield_mpa / expected_stress; // 2.5

    // 1. Exact zero-Poisson case (nu = 0.0): TET4 reproduces uniform uniaxial state to PCG tolerance.
    let req_exact = FeaRequest {
        material: FeaMaterial::new(e_mpa, 0.0, yield_mpa),
        fixed_faces: vec![fixed_face],
        loads: vec![FaceLoad::force(load_face, Vector3::new(force_n, 0.0, 0.0))],
        mesh: FeaMeshConfig {
            element_size_mm: Some(5.0),
            ..FeaMeshConfig::default()
        },
    };
    let res1 = solve_static_stress(&body, &req_exact).expect("exact axial bar solves");
    let res2 = solve_static_stress(&body, &req_exact).expect("repeated axial bar solves");
    assert_bit_identical(&res1, &res2);

    assert!(res1.early_warning_only);
    assert_eq!(res1.disclaimer, EARLY_WARNING_DISCLAIMER);
    assert!(res1.convergence.converged);

    let disp_rel_err = (res1.max_displacement_mm - expected_elongation).abs() / expected_elongation;
    let stress_rel_err = (res1.peak_von_mises_mpa - expected_stress).abs() / expected_stress;
    let sf_rel_err = (res1.safety_factor - expected_sf).abs() / expected_sf;
    eprintln!(
        "[axial nu=0.0] disp={:.6} mm (exact {:.6}, rel_err={:.2e}), stress={:.6} MPa (exact {:.6}, rel_err={:.2e}), iters={}",
        res1.max_displacement_mm,
        expected_elongation,
        disp_rel_err,
        res1.peak_von_mises_mpa,
        expected_stress,
        stress_rel_err,
        res1.convergence.iterations
    );
    assert!(
        disp_rel_err < 1e-5,
        "axial elongation error {disp_rel_err:.3e} exceeded 1e-5"
    );
    assert!(
        stress_rel_err < 1e-5,
        "axial von Mises stress error {stress_rel_err:.3e} exceeded 1e-5"
    );
    assert!(sf_rel_err < 1e-5, "safety factor error {sf_rel_err:.3e}");

    // 2. Equivalent negative pressure (-100 MPa tensile traction on +X face) produces identical result.
    let req_pressure = FeaRequest {
        material: FeaMaterial::new(e_mpa, 0.0, yield_mpa),
        fixed_faces: vec![fixed_face],
        loads: vec![FaceLoad::pressure(load_face, -expected_stress)],
        mesh: req_exact.mesh,
    };
    let res_p = solve_static_stress(&body, &req_pressure).expect("tensile pressure solves");
    assert!(
        (res_p.max_displacement_mm - expected_elongation).abs() / expected_elongation < 1e-5,
        "pressure elongation mismatch: {}",
        res_p.max_displacement_mm
    );
    assert!(
        (res_p.peak_von_mises_mpa - expected_stress).abs() / expected_stress < 1e-5,
        "pressure stress mismatch: {}",
        res_p.peak_von_mises_mpa
    );

    // 3. Realistic steel (nu = 0.3): tip elongation within 2% of F*L/(E*A), mid-span stress within 1%.
    let req_steel = FeaRequest {
        material: FeaMaterial::structural_steel(),
        fixed_faces: vec![fixed_face],
        loads: vec![FaceLoad::force(load_face, Vector3::new(force_n, 0.0, 0.0))],
        mesh: FeaMeshConfig {
            element_size_mm: Some(5.0),
            ..FeaMeshConfig::default()
        },
    };
    let res_steel = solve_static_stress(&body, &req_steel).expect("steel axial bar solves");
    let tip_x_nodes: Vec<f64> = res_steel
        .nodes
        .iter()
        .filter(|n| (n.position.x - 0.5 * l).abs() < 1e-3)
        .map(|n| n.displacement.x)
        .collect();
    let mean_tip_dx = tip_x_nodes.iter().sum::<f64>() / (tip_x_nodes.len() as f64);
    let mid_vm_nodes: Vec<f64> = res_steel
        .nodes
        .iter()
        .filter(|n| n.position.x.abs() < 10.0)
        .map(|n| n.von_mises_mpa)
        .collect();
    let mean_mid_vm = mid_vm_nodes.iter().sum::<f64>() / (mid_vm_nodes.len() as f64);
    let steel_disp_err = (mean_tip_dx - expected_elongation).abs() / expected_elongation;
    let steel_mid_err = (mean_mid_vm - expected_stress).abs() / expected_stress;
    eprintln!(
        "[axial nu=0.3] mean_tip_dx={:.6} mm (err={:.2}%), mean_mid_vm={:.4} MPa (err={:.2}%), peak_vm={:.4} MPa",
        mean_tip_dx,
        steel_disp_err * 100.0,
        mean_mid_vm,
        steel_mid_err * 100.0,
        res_steel.peak_von_mises_mpa
    );
    assert!(
        steel_disp_err < 0.02,
        "steel tip elongation error {:.2}% exceeded 2%",
        steel_disp_err * 100.0
    );
    assert!(
        steel_mid_err < 0.01,
        "steel mid-span von Mises error {:.2}% exceeded 1%",
        steel_mid_err * 100.0
    );
}

#[test]
fn cantilever_beam_converges_to_timoshenko_and_euler_bernoulli_and_is_k0_deterministic() {
    // Cantilever beam: L = 100 mm (X), b = 10 mm (Y), h = 20 mm (Z), fixed at x = -50,
    // downward tip shear load F = -1,000 N in Z on face x = +50.
    let (l, b, h): (f64, f64, f64) = (100.0, 10.0, 20.0);
    let force_z: f64 = -1_000.0;
    let mat = FeaMaterial::structural_steel();
    let e = mat.youngs_modulus_mpa;
    let nu = mat.poisson_ratio;
    let g = e / (2.0 * (1.0 + nu));
    let i_yy = b * h.powi(3) / 12.0;
    let area = b * h;
    let kappa = 10.0 * (1.0 + nu) / (12.0 + 11.0 * nu); // Cowper rectangular shear coefficient

    let delta_eb = force_z.abs() * l.powi(3) / (3.0 * e * i_yy);
    let delta_timoshenko = delta_eb + force_z.abs() * l / (kappa * g * area);
    let root_bending_sigma = 6.0 * force_z.abs() * l / (b * h * h); // 150.0 MPa

    let body = make_prism(l, b, h);
    let fixed_face = face_by_normal(&body, Vector3::new(-1.0, 0.0, 0.0));
    let tip_face = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));

    let run_at = |elem_size: f64, max_nodes: usize| {
        let req = FeaRequest {
            material: mat,
            fixed_faces: vec![fixed_face],
            loads: vec![FaceLoad::force(tip_face, Vector3::new(0.0, 0.0, force_z))],
            mesh: FeaMeshConfig {
                element_size_mm: Some(elem_size),
                max_nodes,
                ..FeaMeshConfig::default()
            },
        };
        let res = solve_static_stress(&body, &req).expect("cantilever beam solves");
        let tip_uz_vals: Vec<f64> = res
            .nodes
            .iter()
            .filter(|n| (n.position.x - 0.5 * l).abs() < 1e-3)
            .map(|n| -n.displacement.z)
            .collect();
        let mean_tip_deflection = tip_uz_vals.iter().sum::<f64>() / (tip_uz_vals.len() as f64);
        (res, mean_tip_deflection)
    };

    let (coarse, coarse_disp) = run_at(10.0, 4_000);
    let (medium, medium_disp) = run_at(5.0, 4_000);
    let (fine, fine_disp) = run_at(3.333_333_333_333_333_5, 8_000);
    let (fine_repeat, _) = run_at(3.333_333_333_333_333_5, 8_000);
    assert_bit_identical(&fine, &fine_repeat);

    let coarse_err = (coarse_disp - delta_timoshenko).abs() / delta_timoshenko;
    let medium_err = (medium_disp - delta_timoshenko).abs() / delta_timoshenko;
    let fine_err = (fine_disp - delta_timoshenko).abs() / delta_timoshenko;
    let fine_eb_err = (fine_disp - delta_eb).abs() / delta_eb;
    let fine_stress_err = (fine.peak_von_mises_mpa - root_bending_sigma).abs() / root_bending_sigma;

    eprintln!(
        "[cantilever] EB={delta_eb:.6} mm, Timoshenko={delta_timoshenko:.6} mm, root_sigma={root_bending_sigma:.2} MPa"
    );
    eprintln!(
        "  coarse (h=10.0, {} nodes, {} tets, {} iters): tip_w={coarse_disp:.6} (err={:.2}%), peak_vm={:.2} MPa",
        coarse.mesh_stats.node_count,
        coarse.mesh_stats.element_count,
        coarse.convergence.iterations,
        coarse_err * 100.0,
        coarse.peak_von_mises_mpa
    );
    eprintln!(
        "  medium (h= 5.0, {} nodes, {} tets, {} iters): tip_w={medium_disp:.6} (err={:.2}%), peak_vm={:.2} MPa",
        medium.mesh_stats.node_count,
        medium.mesh_stats.element_count,
        medium.convergence.iterations,
        medium_err * 100.0,
        medium.peak_von_mises_mpa
    );
    eprintln!(
        "  fine   (h=3.33, {} nodes, {} tets, {} iters): tip_w={fine_disp:.6} (err_T={:.2}%, err_EB={:.2}%), peak_vm={:.2} MPa (err={:.2}%)",
        fine.mesh_stats.node_count,
        fine.mesh_stats.element_count,
        fine.convergence.iterations,
        fine_err * 100.0,
        fine_eb_err * 100.0,
        fine.peak_von_mises_mpa,
        fine_stress_err * 100.0
    );

    assert!(fine.early_warning_only);
    assert_eq!(fine.disclaimer, EARLY_WARNING_DISCLAIMER);
    assert!(
        medium_err < coarse_err && fine_err < medium_err,
        "deflection error must decrease monotonically under mesh refinement: coarse={coarse_err:.4}, medium={medium_err:.4}, fine={fine_err:.4}"
    );
    assert!(
        fine_err < 0.12,
        "fine cantilever tip deflection error {:.2}% exceeded 12% vs Timoshenko",
        fine_err * 100.0
    );
    assert!(
        fine_stress_err < 0.15,
        "fine cantilever root bending stress error {:.2}% exceeded 15% vs 6*F*L/(b*h^2)",
        fine_stress_err * 100.0
    );
}

#[test]
fn holed_bracket_and_l_bracket_solve_deterministically() {
    // 1. Plate with a through hole (curved bore wall sliced by conforming cut-tet mesher).
    let plate = make_prism(40.0, 20.0, 8.0);
    let holed = cut_through_hole(
        &plate,
        Hole {
            centre_x: 0.0,
            centre_y: 0.0,
            radius: 4.0,
        },
    )
    .expect("holed plate cuts cleanly");
    let fixed = face_by_normal(&holed, Vector3::new(-1.0, 0.0, 0.0));
    let loaded = face_by_normal(&holed, Vector3::new(1.0, 0.0, 0.0));
    let req = FeaRequest {
        material: FeaMaterial::aluminum_6061(),
        fixed_faces: vec![fixed],
        loads: vec![FaceLoad::force(loaded, Vector3::new(500.0, 0.0, -250.0))],
        mesh: FeaMeshConfig {
            target_elements_per_axis: 3,
            max_nodes: 3_000,
            ..FeaMeshConfig::default()
        },
    };
    let r1 = solve_static_stress(&holed, &req).expect("holed bracket solves");
    let r2 = solve_static_stress(&holed, &req).expect("holed bracket repeat solves");
    assert_bit_identical(&r1, &r2);
    assert!(r1.early_warning_only);
    assert!(r1.peak_von_mises_mpa > 0.0 && r1.peak_von_mises_mpa.is_finite());
    assert!(r1.max_displacement_mm > 0.0 && r1.max_displacement_mm.is_finite());
    assert!(r1.safety_factor > 0.0 && r1.safety_factor.is_finite());
    assert!(!r1.surface_vertices.is_empty() && !r1.surface_triangles.is_empty());

    // 2. Extruded L-bracket (non-convex planar solid).
    let l_profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 10.0),
        Point2::new(10.0, 10.0),
        Point2::new(10.0, 30.0),
        Point2::new(0.0, 30.0),
    ])
    .expect("valid L profile");
    let l_bracket = extrude(
        &l_profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("L-bracket extrudes");
    let l_fixed = face_by_normal(&l_bracket, Vector3::new(-1.0, 0.0, 0.0));
    let l_loaded = face_by_normal(&l_bracket, Vector3::new(1.0, 0.0, 0.0));
    let l_res = solve_static_stress(
        &l_bracket,
        &FeaRequest {
            material: FeaMaterial::structural_steel(),
            fixed_faces: vec![l_fixed],
            loads: vec![FaceLoad::force(l_loaded, Vector3::new(0.0, -400.0, 0.0))],
            mesh: FeaMeshConfig {
                target_elements_per_axis: 3,
                max_nodes: 3_000,
                ..FeaMeshConfig::default()
            },
        },
    )
    .expect("L-bracket solves");
    assert!(l_res.early_warning_only);
    assert!(l_res.peak_von_mises_mpa > 0.0);
    assert!(l_res.max_displacement_mm > 0.0);
}

#[test]
fn explicit_refusals_cover_unconstrained_open_multishell_bad_material_and_invalid_loads() {
    let body = make_prism(40.0, 10.0, 10.0);
    let fixed_face = face_by_normal(&body, Vector3::new(-1.0, 0.0, 0.0));
    let load_face = face_by_normal(&body, Vector3::new(1.0, 0.0, 0.0));
    let good_load = vec![FaceLoad::force(load_face, Vector3::new(0.0, 0.0, -100.0))];

    // 1. Unconstrained body (0 fixed faces).
    let err = solve_static_stress(
        &body,
        &FeaRequest {
            material: FeaMaterial::structural_steel(),
            fixed_faces: vec![],
            loads: good_load.clone(),
            mesh: FeaMeshConfig::default(),
        },
    )
    .expect_err("unconstrained body must be refused");
    assert!(
        matches!(err, FeaError::UnderConstrained { .. }),
        "got {err:?}"
    );

    // 2. Open sheet body (`BodyKind::Sheet`).
    let mut sheet = body.clone();
    sheet.kind = BodyKind::Sheet;
    let err = solve_static_stress(
        &sheet,
        &FeaRequest {
            material: FeaMaterial::structural_steel(),
            fixed_faces: vec![fixed_face],
            loads: good_load.clone(),
            mesh: FeaMeshConfig::default(),
        },
    )
    .expect_err("open sheet body must be refused");
    assert!(
        matches!(
            err,
            FeaError::NotASolid {
                kind: BodyKind::Sheet
            }
        ),
        "got {err:?}"
    );

    // 3. Solid body missing a face (open shell).
    let mut open_solid = body.clone();
    open_solid.shells[0].faces.pop();
    let err = solve_static_stress(
        &open_solid,
        &FeaRequest {
            material: FeaMaterial::structural_steel(),
            fixed_faces: vec![fixed_face],
            loads: good_load.clone(),
            mesh: FeaMeshConfig::default(),
        },
    )
    .expect_err("open solid shell must be refused");
    assert!(
        matches!(err, FeaError::OpenOrNonManifold { .. }),
        "got {err:?}"
    );

    // 4. Multi-shell body (assembly / disjoint solids).
    let mut multi_shell = body.clone();
    let second_shell = multi_shell.shells[0].clone();
    multi_shell.shells.push(second_shell);
    let err = solve_static_stress(
        &multi_shell,
        &FeaRequest {
            material: FeaMaterial::structural_steel(),
            fixed_faces: vec![fixed_face],
            loads: good_load.clone(),
            mesh: FeaMeshConfig::default(),
        },
    )
    .expect_err("multi-shell body must be refused");
    assert!(
        matches!(err, FeaError::MultiShellOrAssembly { shell_count: 2 }),
        "got {err:?}"
    );

    // 5. Invalid Poisson ratio (nu >= 0.5, nu < 0.0, NaN).
    for bad_nu in [0.5, 0.65, -0.1, f64::NAN, f64::INFINITY] {
        let err = solve_static_stress(
            &body,
            &FeaRequest {
                material: FeaMaterial::new(200_000.0, bad_nu, 250.0),
                fixed_faces: vec![fixed_face],
                loads: good_load.clone(),
                mesh: FeaMeshConfig::default(),
            },
        )
        .expect_err("invalid Poisson ratio must be refused");
        assert!(
            matches!(err, FeaError::InvalidMaterial { .. }),
            "nu={bad_nu}: {err:?}"
        );
    }

    // 6. Invalid Young's modulus / yield strength.
    for bad_e in [0.0, -200_000.0, f64::NAN, f64::INFINITY] {
        let err = solve_static_stress(
            &body,
            &FeaRequest {
                material: FeaMaterial::new(bad_e, 0.3, 250.0),
                fixed_faces: vec![fixed_face],
                loads: good_load.clone(),
                mesh: FeaMeshConfig::default(),
            },
        )
        .expect_err("invalid Young's modulus must be refused");
        assert!(
            matches!(err, FeaError::InvalidMaterial { .. }),
            "E={bad_e}: {err:?}"
        );
    }

    // 7. Non-finite load, zero load, empty loads, and load purely on fixed face.
    for bad_loads in [
        vec![],
        vec![FaceLoad::force(load_face, Vector3::new(f64::NAN, 0.0, 0.0))],
        vec![FaceLoad::force(
            load_face,
            Vector3::new(0.0, f64::INFINITY, 0.0),
        )],
        vec![FaceLoad::force(load_face, Vector3::ZERO)],
        vec![FaceLoad::pressure(load_face, f64::NAN)],
        vec![FaceLoad::pressure(load_face, 0.0)],
        vec![FaceLoad::force(fixed_face, Vector3::new(0.0, 0.0, -100.0))],
    ] {
        let err = solve_static_stress(
            &body,
            &FeaRequest {
                material: FeaMaterial::structural_steel(),
                fixed_faces: vec![fixed_face],
                loads: bad_loads.clone(),
                mesh: FeaMeshConfig::default(),
            },
        )
        .expect_err("invalid load must be refused");
        assert!(
            matches!(err, FeaError::InvalidLoad { .. }),
            "loads={bad_loads:?}: {err:?}"
        );
    }

    // 8. Unknown face ID.
    let err = solve_static_stress(
        &body,
        &FeaRequest {
            material: FeaMaterial::structural_steel(),
            fixed_faces: vec![FaceId::new(999_999)],
            loads: good_load,
            mesh: FeaMeshConfig::default(),
        },
    )
    .expect_err("unknown face must be refused");
    assert!(matches!(err, FeaError::UnknownFace { .. }), "got {err:?}");
}
