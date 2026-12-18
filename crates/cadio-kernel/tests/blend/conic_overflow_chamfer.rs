use super::*;

#[test]
fn conic_fillets_are_valid_and_distinct_from_circular() {
    let body = boxed(10.0, 10.0, 10.0);
    let edge = edge_between(
        &body,
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, 5.0),
    );
    let tol = Tolerance::default();
    let g1 = fillet_edges_with_continuity(&body, &[edge], 1.5, BlendContinuity::G1Circular, tol)
        .expect("G1 circular fillet");
    let parabolic = fillet_edges_with_continuity(
        &body,
        &[edge],
        1.5,
        BlendContinuity::Conic { rho: 0.5 },
        tol,
    )
    .expect("parabolic conic fillet");
    let hyperbolic = fillet_edges_with_continuity(
        &body,
        &[edge],
        1.5,
        BlendContinuity::Conic { rho: 0.7 },
        tol,
    )
    .expect("hyperbolic conic fillet");

    validate::validate(&parabolic.body).expect("valid parabolic conic blend");
    validate::validate(&hyperbolic.body).expect("valid hyperbolic conic blend");
    let mesh_p = tessellate::tessellate(&parabolic.body, tol).expect("parabolic mesh");
    let mesh_h = tessellate::tessellate(&hyperbolic.body, tol).expect("hyperbolic mesh");
    assert!(tessellate::is_closed(&mesh_p));
    assert!(tessellate::is_closed(&mesh_h));

    let v_g1 = mass::volume(&g1.body);
    let v_p = mass::volume(&parabolic.body);
    let v_h = mass::volume(&hyperbolic.body);
    assert!(
        (v_p - v_g1).abs() > 1e-3,
        "parabolic {v_p} vs circular {v_g1}"
    );
    assert!(
        (v_h - v_g1).abs() > 1e-3,
        "hyperbolic {v_h} vs circular {v_g1}"
    );
    assert!(
        (v_h - v_p).abs() > 1e-3,
        "hyperbolic {v_h} vs parabolic {v_p}"
    );

    for bad in [0.0, 1.0, -0.25, f64::NAN, f64::INFINITY] {
        let err = fillet_edges_with_continuity(
            &body,
            &[edge],
            1.5,
            BlendContinuity::Conic { rho: bad },
            tol,
        )
        .unwrap_err();
        assert!(
            matches!(err, cadio_kernel::KernelError::Degenerate { .. }),
            "{err}"
        );
    }
}

#[test]
fn multi_edge_overflow_fillet_trims_and_rolls_over_validly() {
    let tol = Tolerance::default();
    let body = boxed(2.0, 10.0, 10.0);
    let top_right = edge_between(
        &body,
        corner(&body, 1.0, -5.0, 5.0),
        corner(&body, 1.0, 5.0, 5.0),
    );
    let bottom_right = edge_between(
        &body,
        corner(&body, 1.0, -5.0, -5.0),
        corner(&body, 1.0, 5.0, -5.0),
    );
    let top_left = edge_between(
        &body,
        corner(&body, -1.0, -5.0, 5.0),
        corner(&body, -1.0, 5.0, 5.0),
    );
    let bottom_left = edge_between(
        &body,
        corner(&body, -1.0, -5.0, -5.0),
        corner(&body, -1.0, 5.0, -5.0),
    );
    for mode in [OverflowMode::TrimAtKeepEdge, OverflowMode::RollOverKeepEdge] {
        let res = fillet_edges_with_overflow(
            &body,
            &[top_right, bottom_right],
            &[top_left, bottom_left],
            2.5,
            mode,
            tol,
        )
        .expect("multi-edge overflow fillet");
        validate::validate(&res.body).expect("valid multi-edge overflow body");
        let mesh = tessellate::tessellate(&res.body, tol).expect("mesh");
        assert!(tessellate::is_closed(&mesh));
    }
}

#[test]
fn circular_rim_chamfer_matches_frustum_volume_exactly() {
    let radius = 5.0;
    let height = 10.0;
    let distance = 1.0;
    let body = boss(radius, height);
    let edge = rim(&body, radius, height * 0.5);
    let tol = Tolerance::default();
    let chamfered = chamfer_edges(&body, &[edge], distance, tol).expect("rim chamfer");
    validate::validate(&chamfered.body).expect("valid rim chamfer");
    let cones = chamfered
        .body
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, SurfaceDef::Cone { .. }))
        .count();
    assert_eq!(cones, 1, "rim chamfer is one exact conical face");
    // Removed corner wedge: cylinder slice over the setback minus the frustum beneath the cone.
    let cylinder_slice = std::f64::consts::PI * radius * radius * distance;
    let frustum = std::f64::consts::PI * distance / 3.0
        * ((radius - distance).powi(2) + radius * (radius - distance) + radius * radius);
    let expected = std::f64::consts::PI * radius * radius * height - (cylinder_slice - frustum);
    let measured = mass::volume(&chamfered.body);
    assert!(
        (measured - expected).abs() < 1e-6,
        "rim chamfer volume {measured} vs exact {expected}"
    );
}
