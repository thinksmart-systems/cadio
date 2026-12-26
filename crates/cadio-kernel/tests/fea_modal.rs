//! Integration tests for pure-Rust conceptual modal CAE (`K * phi = omega^2 * M * phi`).
//!
//! Verifies the 240 x 20 x 6 mm 6061-T6 aluminum fixed-free cantilever beam 1st bending frequency
//! against closed-form Euler-Bernoulli theory (`<= 3%` error), mass-orthonormality
//! (`|phi_i^T M phi_j - delta_ij| <= 1e-6`), K0 bit-identity, mandatory `early_warning_only: true`,
//! and negative-control refusals.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_kernel::fea::{
    EARLY_WARNING_DISCLAIMER, FeaError, ModalMaterial, ModalRequest,
    euler_bernoulli_cantilever_first_hz, solve_modal_analysis,
};
use cadio_kernel::{Limit, extrude};
use cadio_model::{Body, BodyKind, FaceId, Profile, Sense, SurfaceDef, Tolerance};

fn find_min_x_face(body: &Body) -> FaceId {
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { normal, .. }) = body.surfaces.get(face.surface.0) {
                let outward = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                if outward.x < -0.999 {
                    return face.face_id();
                }
            }
        }
    }
    panic!("no -X root face found on cantilever beam");
}

#[test]
fn cantilever_beam_first_bending_mode_matches_euler_bernoulli_within_three_percent() {
    // 240 x 20 x 6 mm 6061-T6 aluminum rectangular cantilever beam (`L=240`, `b=20`, `h=6`).
    let beam = extrude(
        &Profile::rectangle(240.0, 20.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("cantilever beam");
    let fixed_root = find_min_x_face(&beam);
    let mat = ModalMaterial::aluminum_6061(); // E=68,900 MPa, nu=0.33, rho=2,700 kg/m^3

    let req = ModalRequest::new(mat, vec![fixed_root], 4);
    let res1 = solve_modal_analysis(&beam, &req).expect("modal solve 1");
    let res2 = solve_modal_analysis(&beam, &req).expect("modal solve 2");

    // K0 bit-identical determinism.
    assert_eq!(
        res1, res2,
        "consecutive modal solves must be K0 bit-identical"
    );

    // Mandatory early-warning disclaimer contract.
    assert!(res1.early_warning_only);
    assert_eq!(res1.disclaimer, EARLY_WARNING_DISCLAIMER);
    assert_eq!(res1.modes.len(), 4);

    // Frequencies must be strictly positive and sorted ascending.
    for pair in res1.modes.windows(2) {
        assert!(pair[0].frequency_hz > 0.0);
        assert!(pair[0].frequency_hz <= pair[1].frequency_hz);
    }

    // Mass-orthonormality gate: `|phi_i^T M phi_j - delta_ij| <= 1e-6`.
    assert!(
        res1.convergence.max_orthogonality_error <= 1e-6,
        "mass orthogonality error {:.3e} exceeded 1e-6",
        res1.convergence.max_orthogonality_error
    );

    // Closed-form Euler-Bernoulli 1st bending frequency verification (`<= 3%` error).
    let expected_f1 = euler_bernoulli_cantilever_first_hz(
        240.0,
        20.0,
        6.0,
        mat.youngs_modulus_mpa,
        mat.density_kg_m3,
    );
    let computed_f1 = res1.modes[0].frequency_hz;
    let rel_err = (computed_f1 - expected_f1).abs() / expected_f1;
    eprintln!(
        "Modal cantilever 240x20x6 Al6061: computed f1 = {computed_f1:.3} Hz, Euler-Bernoulli f1 = {expected_f1:.3} Hz, rel_err = {:.2}% (TET10 nodes={}, DOFs={}, iters={}, orth_err={:.2e})",
        rel_err * 100.0,
        res1.mesh_stats.tet10_node_count,
        res1.mesh_stats.free_dof_count,
        res1.convergence.subspace_iterations,
        res1.convergence.max_orthogonality_error,
    );
    assert!(
        rel_err <= 0.03,
        "1st bending mode {computed_f1:.3} Hz diverged {:.2}% from Euler-Bernoulli {expected_f1:.3} Hz (limit 3.0%)",
        rel_err * 100.0
    );
}

#[test]
fn invalid_modal_inputs_refuse_upfront_with_typed_fea_error() {
    let beam = extrude(
        &Profile::rectangle(60.0, 20.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("beam");
    let fixed_root = find_min_x_face(&beam);

    // 1. Non-positive density -> InvalidMaterial.
    let bad_rho = ModalRequest::new(ModalMaterial::new(68_900.0, 0.33, 0.0), vec![fixed_root], 3);
    assert!(matches!(
        solve_modal_analysis(&beam, &bad_rho),
        Err(FeaError::InvalidMaterial { .. })
    ));

    // 2. NaN density -> InvalidMaterial.
    let nan_rho = ModalRequest::new(
        ModalMaterial::new(68_900.0, 0.33, f64::NAN),
        vec![fixed_root],
        3,
    );
    assert!(matches!(
        solve_modal_analysis(&beam, &nan_rho),
        Err(FeaError::InvalidMaterial { .. })
    ));

    // 3. Zero requested modes -> InvalidMaterial.
    let zero_modes = ModalRequest::new(ModalMaterial::aluminum_6061(), vec![fixed_root], 0);
    assert!(matches!(
        solve_modal_analysis(&beam, &zero_modes),
        Err(FeaError::InvalidMaterial { .. })
    ));

    // 4. Zero fixed boundary faces -> UnderConstrained.
    let unfixed = ModalRequest::new(ModalMaterial::aluminum_6061(), vec![], 3);
    assert!(matches!(
        solve_modal_analysis(&beam, &unfixed),
        Err(FeaError::UnderConstrained { .. })
    ));

    // 5. Unknown FaceId -> UnknownFace.
    let unknown_face = ModalRequest::new(
        ModalMaterial::aluminum_6061(),
        vec![FaceId::new(999_999)],
        3,
    );
    assert!(matches!(
        solve_modal_analysis(&beam, &unknown_face),
        Err(FeaError::UnknownFace { .. })
    ));

    // 6. Open sheet body -> NotASolid.
    let mut sheet = beam.clone();
    sheet.kind = BodyKind::Sheet;
    let sheet_req = ModalRequest::new(ModalMaterial::aluminum_6061(), vec![fixed_root], 3);
    assert!(matches!(
        solve_modal_analysis(&sheet, &sheet_req),
        Err(FeaError::NotASolid { .. })
    ));
}
