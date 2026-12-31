//! Integration and performance tests for analytic `Helix` / `CoilSpring` B-Rep primitives.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::PI;
use std::time::Instant;

use cadio_kernel::spring::{CoilSpringSpec, Helix, SpringEndStyle, SpringError, build_coil_spring};
use cadio_kernel::{mass, tessellate, validate};
use cadio_model::{BodyKind, SurfaceDef, Tolerance};

fn body_z_bounds(body: &cadio_model::Body) -> (f64, f64) {
    let tris = tessellate::tessellate(body, Tolerance::for_scale(body.extent().max(1.0)))
        .expect("tessellate");
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for t in &tris {
        for p in [t.a, t.b, t.c] {
            z_min = z_min.min(p.z);
            z_max = z_max.max(p.z);
        }
    }
    (z_min, z_max)
}

#[test]
fn analytic_helix_arc_length_and_orthonormal_frame() {
    let h = Helix::new(23.0, 12.0, 8.0, 3.0, true);
    let expected_len = 8.0 * (2.0 * PI * 23.0).hypot(12.0);
    assert!((h.arc_length() - expected_len).abs() < 1e-10);

    for step in 0..=16 {
        let t = step as f64 / 16.0;
        let f = h.frame_at(t);
        assert!((f.tangent.length() - 1.0).abs() < 1e-12);
        assert!((f.radial.length() - 1.0).abs() < 1e-12);
        assert!((f.binormal.length() - 1.0).abs() < 1e-12);
        assert!(f.tangent.dot(f.radial).abs() < 1e-12);
        assert!(f.tangent.dot(f.binormal).abs() < 1e-12);
        assert!(f.radial.dot(f.binormal).abs() < 1e-12);
        assert!(f.binormal.z > 0.0);
        assert!(f.point.distance(h.point_at(t)) < 1e-12);
    }
}

#[test]
fn open_coil_spring_watertight_and_exact_wire_volume_parity() {
    for right_handed in [true, false] {
        let spec = CoilSpringSpec::new(4.0, 28.0, 5.0, 70.0)
            .with_end_style(SpringEndStyle::Open)
            .with_right_handed(right_handed);
        let props = spec.validate().expect("valid open spring");
        let body = build_coil_spring(&spec, Tolerance::default()).expect("build open spring");

        assert_eq!(body.kind, BodyKind::Solid);
        validate::validate(&body).expect("open spring validates");

        let tris = tessellate::tessellate(&body, Tolerance::for_scale(100.0))
            .expect("open spring tessellates");
        assert!(
            tessellate::is_closed(&tris),
            "open spring (right_handed={right_handed}) mesh must be watertight"
        );

        let mesh_vol = tessellate::mesh_volume(&tris);
        let kernel_vol = mass::volume(&body);
        let wire_area = PI * (spec.wire_diameter_mm * 0.5).powi(2);
        let expected_vol = props.wire_length_mm * wire_area;

        let rel_kernel = (kernel_vol - expected_vol).abs() / expected_vol;
        let rel_mesh = (mesh_vol - expected_vol).abs() / expected_vol;
        assert!(
            rel_kernel < 5e-3,
            "open spring kernel volume parity failed: kernel={kernel_vol:.3}, expected={expected_vol:.3}, rel={rel_kernel:.5}"
        );
        assert!(
            rel_mesh < 1e-2,
            "open spring mesh volume parity failed: mesh={mesh_vol:.3}, expected={expected_vol:.3}, rel={rel_mesh:.5}"
        );

        let (z_min, z_max) = body_z_bounds(&body);
        assert!(
            z_min.abs() < 0.15 && (z_max - 70.0).abs() < 0.15,
            "open spring Z bounds should span [0, 70], got [{z_min:.4}, {z_max:.4}]"
        );
    }
}

#[test]
fn closed_and_ground_spring_has_planar_ground_caps_watertight_mesh_and_volume_parity() {
    for right_handed in [true, false] {
        for travel in [0.0_f64, 19.0, 38.0] {
            let spec = CoilSpringSpec::new(6.0, 46.0, 8.0, 128.0)
                .with_travel(travel)
                .with_right_handed(right_handed)
                .with_end_style(SpringEndStyle::ClosedAndGround);
            let props = spec.validate().expect("valid closed-and-ground spring");
            let body = build_coil_spring(&spec, Tolerance::default())
                .expect("build closed-and-ground spring");

            assert_eq!(body.kind, BodyKind::Solid);
            validate::validate(&body).expect("closed-and-ground spring validates");

            // Confirm planar horizontal ground cap faces at z = 0 and z = working_length.
            let expected_len = 128.0 - travel;
            let has_bottom_ground = body.surfaces.iter().any(|s| {
                matches!(
                    s,
                    SurfaceDef::Plane { origin, normal }
                        if origin.z.abs() < 1e-9 && (normal.z + 1.0).abs() < 1e-9
                )
            });
            let has_top_ground = body.surfaces.iter().any(|s| {
                matches!(
                    s,
                    SurfaceDef::Plane { origin, normal }
                        if (origin.z - expected_len).abs() < 1e-9 && (normal.z - 1.0).abs() < 1e-9
                )
            });
            assert!(
                has_bottom_ground && has_top_ground,
                "ClosedAndGround spring must carry exact horizontal planar ground faces at z=0 and z={expected_len}"
            );

            let display_tol = Tolerance::for_scale(expected_len)
                .with_linear((expected_len * 1e-3).max(1e-4))
                .expect("valid display tol");
            let tris = tessellate::tessellate(&body, display_tol)
                .expect("closed-and-ground spring tessellates");
            assert!(
                tessellate::is_closed(&tris),
                "closed-and-ground spring (rh={right_handed}, travel={travel}) must be watertight"
            );

            let (z_min, z_max) = body_z_bounds(&body);
            assert!(
                z_min.abs() < 1e-4 && (z_max - expected_len).abs() < 1e-4,
                "ClosedAndGround spring Z bounds must equal [0, {expected_len}], got [{z_min:.5}, {z_max:.5}]"
            );

            let kernel_vol = mass::volume(&body);
            let rel_err =
                (kernel_vol - props.analytical_volume_mm3).abs() / props.analytical_volume_mm3;
            assert!(
                rel_err < 5e-3,
                "ClosedAndGround volume parity failed (rh={right_handed}, travel={travel}): \
                 kernel={kernel_vol:.3}, analytical={:.3}, rel={rel_err:.5}",
                props.analytical_volume_mm3
            );
        }
    }
}

#[test]
fn coil_bind_and_invalid_geometry_are_refused_with_structured_errors() {
    // 1. Exact solid height (10 * 6 = 60 mm) and over-compression refused as CoilBind.
    let at_solid = CoilSpringSpec::new(6.0, 46.0, 8.0, 128.0).with_compressed_length(60.0);
    assert!(
        matches!(
            build_coil_spring(&at_solid, Tolerance::default()),
            Err(SpringError::CoilBind { .. })
        ),
        "exact solid height must trigger CoilBind"
    );

    let over_travel = CoilSpringSpec::new(6.0, 46.0, 8.0, 128.0).with_travel(70.0);
    let err = build_coil_spring(&over_travel, Tolerance::default()).expect_err("coil bind");
    assert!(matches!(err, SpringError::CoilBind { .. }));
    assert!(err.to_string().to_lowercase().contains("coil bind"));

    // 2. Mean diameter <= wire diameter refused.
    let self_intersect = CoilSpringSpec::new(10.0, 10.0, 5.0, 80.0);
    assert!(matches!(
        build_coil_spring(&self_intersect, Tolerance::default()),
        Err(SpringError::MeanDiameterTooSmall { .. })
    ));

    let smaller_mean = CoilSpringSpec::new(10.0, 8.0, 5.0, 80.0);
    assert!(matches!(
        build_coil_spring(&smaller_mean, Tolerance::default()),
        Err(SpringError::MeanDiameterTooSmall { .. })
    ));

    // 3. Invalid scalar bounds refused.
    for bad in [
        CoilSpringSpec::new(0.0, 30.0, 5.0, 80.0),
        CoilSpringSpec::new(-2.0, 30.0, 5.0, 80.0),
        CoilSpringSpec::new(4.0, 30.0, 0.25, 80.0),
        CoilSpringSpec::new(4.0, 30.0, 5.0, 80.0).with_travel(-1.0),
        CoilSpringSpec::new(4.0, 30.0, 5.0, 80.0).with_compressed_length(90.0),
        CoilSpringSpec::new(f64::NAN, 30.0, 5.0, 80.0),
    ] {
        assert!(
            matches!(
                build_coil_spring(&bad, Tolerance::default()),
                Err(SpringError::InvalidDimension { .. })
            ),
            "expected InvalidDimension for {bad:?}"
        );
    }
}

#[test]
fn coil_spring_construction_is_deterministic_bit_for_bit() {
    let spec = CoilSpringSpec::new(6.0, 46.0, 8.0, 128.0).with_travel(19.0);
    let a = build_coil_spring(&spec, Tolerance::default()).expect("first build");
    let b = build_coil_spring(&spec, Tolerance::default()).expect("second build");
    assert_eq!(a.vertices.len(), b.vertices.len());
    assert_eq!(a.edges.len(), b.edges.len());
    assert_eq!(a.face_count(), b.face_count());
    assert_eq!(mass::volume(&a).to_bits(), mass::volume(&b).to_bits());
}

#[test]
fn eight_turn_coil_spring_rebuild_and_display_tessellation_latency() {
    let spec = CoilSpringSpec::new(6.0, 46.0, 8.0, 128.0).with_travel(19.0);
    let display_tol = Tolerance::for_scale(109.0)
        .with_linear(0.109)
        .expect("display tol");

    // Warm up once, then measure 5 consecutive rebuild + display tessellation cycles.
    let warm = build_coil_spring(&spec, Tolerance::default()).expect("warm build");
    let _ = tessellate::tessellate(&warm, display_tol).expect("warm tess");

    let start = Instant::now();
    let iters = 5;
    let mut tri_count = 0usize;
    for k in 0..iters {
        let s = CoilSpringSpec::new(6.0, 46.0, 8.0, 128.0).with_travel(k as f64 * 7.5);
        let body = build_coil_spring(&s, Tolerance::default()).expect("build");
        let tris = tessellate::tessellate(&body, display_tol).expect("tess");
        tri_count = tris.len();
    }
    let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    eprintln!(
        "8-turn ClosedAndGround coil spring avg rebuild + display tessellation: {avg_ms:.2} ms ({tri_count} tris)"
    );
    assert!(
        tri_count > 1000 && tri_count < 80_000,
        "unexpected tri count {tri_count}"
    );
    #[cfg(not(debug_assertions))]
    assert!(
        avg_ms < 25.0,
        "release 8-turn spring rebuild + tessellation must stay < 25 ms, got {avg_ms:.2} ms"
    );
}
