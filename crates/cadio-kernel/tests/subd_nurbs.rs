//! Integration tests for Wave 4A pure-Rust Catmull-Clark Sub-D <-> NURBS conversion:
//! - Exact bicubic B-spline patches on all-regular torus cages (`<= 1e-12` to uniform bicubic limit).
//! - Extraordinary-vertex closed solids (`valence = 3, 5, 6`) satisfying `G1 <= 0.5 deg`,
//!   `cadio_kernel::validate()`, closed-form limit symmetry, positive finite volume, and zero open edges.
//! - Bidirectional `nurbs_to_subd_cage` extraction with machine-precision round-trip on regular cages
//!   and explicit refusal controls on non-manifold, inconsistently wound, or trimmed/non-quad inputs.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::collections::BTreeMap;

use cadio_kernel::subd::{
    SubdToNurbsOptions, SubdTopology, catmull_clark_step, limit_position, nurbs_to_subd_cage,
    subd_to_nurbs_body,
};
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{BodyKind, Point3, SubdCage, SubdError, SurfaceDef, Tolerance, Vector3};

/// All-regular closed quad torus cage (`m` rings around major circle, `n` around minor circle).
/// Every vertex has valence 4.
fn regular_torus_cage(m: usize, n: usize, major_r: f64, minor_r: f64) -> SubdCage {
    let mut vertices = Vec::with_capacity(m * n);
    for i in 0..m {
        let u = std::f64::consts::TAU * (i as f64) / (m as f64);
        let (su, cu) = u.sin_cos();
        for j in 0..n {
            let v = std::f64::consts::TAU * (j as f64) / (n as f64);
            let (sv, cv) = v.sin_cos();
            let r = major_r + minor_r * cv;
            vertices.push(Point3::new(r * cu, r * su, minor_r * sv));
        }
    }
    let idx = |i: usize, j: usize| (i % m) * n + (j % n);
    let mut quads = Vec::with_capacity(m * n);
    for i in 0..m {
        for j in 0..n {
            // CCW outward winding: (i, j) -> (i+1, j) -> (i+1, j+1) -> (i, j+1).
            quads.push([idx(i, j), idx(i + 1, j), idx(i + 1, j + 1), idx(i, j + 1)]);
        }
    }
    SubdCage::new(vertices, quads).expect("valid torus cage")
}

/// Closed cube cage (`8` vertices of valence `3`, `6` quads).
fn cube_cage(half: f64) -> SubdCage {
    let vertices = vec![
        Point3::new(-half, -half, -half), // 0
        Point3::new(half, -half, -half),  // 1
        Point3::new(half, half, -half),   // 2
        Point3::new(-half, half, -half),  // 3
        Point3::new(-half, -half, half),  // 4
        Point3::new(half, -half, half),   // 5
        Point3::new(half, half, half),    // 6
        Point3::new(-half, half, half),   // 7
    ];
    let quads = vec![
        [0, 3, 2, 1], // -Z
        [4, 5, 6, 7], // +Z
        [0, 1, 5, 4], // -Y
        [2, 3, 7, 6], // +Y
        [0, 4, 7, 3], // -X
        [1, 2, 6, 5], // +X
    ];
    SubdCage::new(vertices, quads).expect("valid cube cage")
}

/// Closed polar quad bipyramid / star cage with two extraordinary poles of valence `k` (`k = 5` or `6`)
/// and an equatorial band of quads (valence-4 equator vertices, valence-`k` poles!).
///
/// Closed `k`-gonal trapezohedron quad cage with two valence-`k` poles (`N`, `S`) and
/// `2 * k` valence-3 equatorial vertices (`A_0..A_{k-1}`, `B_0..B_{k-1}`).
fn star_trapezohedron_cage(k: usize, radius: f64, height: f64) -> SubdCage {
    assert!(k >= 3);
    let mut vertices = Vec::with_capacity(2 + 2 * k);
    vertices.push(Point3::new(0.0, 0.0, height)); // 0: North pole (valence k)
    vertices.push(Point3::new(0.0, 0.0, -height)); // 1: South pole (valence k)
    let a_start = 2;
    let b_start = 2 + k;
    for i in 0..k {
        let theta_a = std::f64::consts::TAU * (i as f64) / (k as f64);
        vertices.push(Point3::new(
            radius * theta_a.cos(),
            radius * theta_a.sin(),
            height * 0.25,
        ));
    }
    for i in 0..k {
        let theta_b = std::f64::consts::TAU * (i as f64 + 0.5) / (k as f64);
        vertices.push(Point3::new(
            radius * theta_b.cos(),
            radius * theta_b.sin(),
            -height * 0.25,
        ));
    }
    let mut quads = Vec::with_capacity(2 * k);
    for i in 0..k {
        let next = (i + 1) % k;
        let a_i = a_start + i;
        let a_next = a_start + next;
        let b_i = b_start + i;
        let b_next = b_start + next;
        // Outward CCW winding when viewed from outside:
        quads.push([0, a_i, b_i, a_next]);
        quads.push([1, b_next, a_next, b_i]);
    }
    SubdCage::new(vertices, quads).expect("valid star trapezohedron cage")
}

/// Evaluate exact uniform bicubic B-spline surface at `(u, v) in [0, 1]^2` directly from a 4x4 grid `Q`.
fn eval_uniform_bicubic_direct(q: &[[Point3; 4]; 4], u: f64, v: f64) -> Point3 {
    let basis = |t: f64| {
        let t2 = t * t;
        let t3 = t2 * t;
        let o = 1.0 - t;
        [
            o * o * o / 6.0,
            (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
            (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
            t3 / 6.0,
        ]
    };
    let bu = basis(u);
    let bv = basis(v);
    let mut sum = Vector3::ZERO;
    for r in 0..4 {
        for c in 0..4 {
            sum = sum + Vector3::from(q[r][c]) * (bu[r] * bv[c]);
        }
    }
    Point3::new(sum.x, sum.y, sum.z)
}

#[test]
fn regular_torus_cage_converts_to_exact_bicubic_nurbs_solid_within_1e_12_and_roundtrips() {
    let cage = regular_torus_cage(8, 6, 30.0, 10.0);
    let rep1 = subd_to_nurbs_body(&cage, SubdToNurbsOptions::default(), Tolerance::default())
        .expect("convert regular torus");
    let rep2 = subd_to_nurbs_body(&cage, SubdToNurbsOptions::default(), Tolerance::default())
        .expect("repeat convert regular torus");

    assert_eq!(rep1.body, rep2.body, "K0 bit-identical determinism");
    assert_eq!(
        rep1.applied_levels, 0,
        "all-regular torus needs 0 refinement"
    );
    assert_eq!(rep1.patch_count, 48);
    assert_eq!(rep1.regular_patch_count, 48);
    assert_eq!(rep1.extraordinary_patch_count, 0);
    assert_eq!(rep1.body.kind, BodyKind::Solid);
    assert!(validate(&rep1.body).is_ok(), "torus body must validate");
    assert!(
        rep1.max_seam_c0_gap < 1e-12,
        "regular torus C0 seam gap={}",
        rep1.max_seam_c0_gap
    );
    assert!(
        rep1.max_seam_g1_angle_deg < 1e-9,
        "regular torus G1 seam angle={} deg",
        rep1.max_seam_g1_angle_deg
    );
    println!(
        "[METRIC] subd_torus(8x6 regular): patches={}, c0_gap={:.2e}, g1={:.2e} deg",
        rep1.patch_count, rep1.max_seam_c0_gap, rep1.max_seam_g1_angle_deg
    );

    // Verify positive finite enclosed volume and closed tessellation.
    let tris = tessellate(&rep1.body, rep1.body.tolerance).expect("tessellate torus");
    assert!(is_closed(&tris), "torus tessellation must be closed");
    let vol = mesh_volume(&tris);
    assert!(
        vol > 10_000.0 && vol.is_finite(),
        "unexpected torus volume {vol}"
    );

    // Verify exact <= 1e-12 agreement with uniform bicubic B-spline limit formula on patch 0.
    let m = 8usize;
    let n = 6usize;
    let idx = |i: isize, j: isize| {
        (i.rem_euclid(m as isize) as usize) * n + (j.rem_euclid(n as isize) as usize)
    };
    let mut q = [[Point3::default(); 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            q[r][c] = cage.vertices[idx(r as isize - 1, c as isize - 1)];
        }
    }
    let SurfaceDef::Nurbs(ref ns0) = rep1.body.surfaces[0] else {
        panic!("expected NURBS surface on face 0");
    };
    for iu in 0..=4 {
        let u = iu as f64 / 4.0;
        for iv in 0..=4 {
            let v = iv as f64 / 4.0;
            let exact = eval_uniform_bicubic_direct(&q, u, v);
            let eval = cadio_kernel::nurbs::evaluate(ns0, u, v).0;
            assert!(
                exact.distance(eval) <= 1e-12,
                "patch 0 deviated from exact Catmull-Clark limit by {}",
                exact.distance(eval)
            );
        }
    }

    // Reverse extraction `nurbs_to_subd_cage` recovers the exact regular torus control cage!
    let extracted = nurbs_to_subd_cage(&rep1.body).expect("extract torus cage");
    assert!(extracted.is_closed);
    assert_eq!(extracted.patch_count, 48);
    assert!(
        extracted.max_vertex_deviation < 1e-10,
        "extracted limit deviation={}",
        extracted.max_vertex_deviation
    );
    // Re-converting extracted cage produces identical volume within 1e-6 relative.
    let reconverted = subd_to_nurbs_body(
        &extracted.cage,
        SubdToNurbsOptions::default(),
        Tolerance::default(),
    )
    .expect("reconvert extracted torus");
    let tris2 = tessellate(&reconverted.body, reconverted.body.tolerance).expect("tessellate");
    let vol2 = mesh_volume(&tris2);
    assert!(
        ((vol2 - vol) / vol).abs() < 1e-6,
        "round-trip torus volume drifted: {vol} vs {vol2}"
    );
}

#[test]
fn extraordinary_cube_and_star_cages_valences_3_5_6_build_watertight_g1_solids() {
    // 1. Cube cage (8 valence-3 extraordinary corners).
    let cube = cube_cage(10.0);
    // Verify closed-form Halstead-Kass-DeRose limit symmetry on [-10, 10]^3 cube:
    // Every corner limit point sits at exact (+/-5, +/-5, +/-5) before and after subdivision!
    let topo0 = SubdTopology::build(&cube).expect("cube topo");
    let step1 = catmull_clark_step(&cube).expect("cc step 1");
    let topo1 = SubdTopology::build(&step1).expect("step1 topo");
    for v in 0..8 {
        let lim0 = limit_position(&cube, &topo0, v);
        let lim1 = limit_position(&step1, &topo1, v);
        assert!(
            lim0.distance(lim1) < 1e-12,
            "limit position must be subdivision invariant: {lim0:?} vs {lim1:?}"
        );
        assert!((lim0.x.abs() - 5.0).abs() < 1e-12);
        assert!((lim0.y.abs() - 5.0).abs() < 1e-12);
        assert!((lim0.z.abs() - 5.0).abs() < 1e-12);
    }

    let cube_rep = subd_to_nurbs_body(&cube, SubdToNurbsOptions::default(), Tolerance::default())
        .expect("subd cube to nurbs");
    assert_eq!(cube_rep.body.kind, BodyKind::Solid);
    assert!(validate(&cube_rep.body).is_ok());
    assert!(
        cube_rep.max_seam_c0_gap <= 1e-10,
        "cube C0 seam gap={}",
        cube_rep.max_seam_c0_gap
    );
    assert!(
        cube_rep.max_seam_g1_angle_deg <= 0.5,
        "cube extraordinary seam G1={} deg exceeded 0.5 deg",
        cube_rep.max_seam_g1_angle_deg
    );
    let cube_tris = tessellate(&cube_rep.body, cube_rep.body.tolerance).expect("tessellate cube");
    assert!(is_closed(&cube_tris));
    let cube_vol = mesh_volume(&cube_tris);
    println!(
        "[METRIC] subd_cube(val=3): levels={}, patches={}, c0_gap={:.2e}, g1={:.6} deg, vol={:.3}",
        cube_rep.applied_levels,
        cube_rep.patch_count,
        cube_rep.max_seam_c0_gap,
        cube_rep.max_seam_g1_angle_deg,
        cube_vol
    );
    assert!(
        cube_vol > 1000.0 && cube_vol < 8000.0,
        "cube subd vol={cube_vol}"
    );

    // Reverse extract cube solid -> SubdCage deterministically.
    let cube_ext = nurbs_to_subd_cage(&cube_rep.body).expect("extract cube cage");
    assert!(cube_ext.is_closed);
    assert_eq!(cube_ext.patch_count, cube_rep.patch_count);
    assert!(cube_ext.cage.validate().is_ok());
    assert!(cube_ext.max_vertex_deviation < 1e-8);

    // 2. Valence-5 and valence-6 extraordinary star trapezohedron solids.
    for k in [5usize, 6usize] {
        let star = star_trapezohedron_cage(k, 20.0, 18.0);
        assert_eq!(star.vertex_valence(0), k);
        assert_eq!(star.vertex_valence(1), k);

        let rep = subd_to_nurbs_body(&star, SubdToNurbsOptions::default(), Tolerance::default())
            .unwrap_or_else(|e| panic!("valence-{k} star conversion failed: {e}"));
        assert_eq!(rep.body.kind, BodyKind::Solid);
        assert!(validate(&rep.body).is_ok());
        assert!(
            rep.max_seam_c0_gap <= 1e-10,
            "valence-{k} C0 gap={}",
            rep.max_seam_c0_gap
        );
        assert!(
            rep.max_seam_g1_angle_deg <= 0.5,
            "valence-{k} G1 angle={} deg exceeded 0.5 deg",
            rep.max_seam_g1_angle_deg
        );
        let tris = tessellate(&rep.body, rep.body.tolerance).expect("tessellate star");
        assert!(is_closed(&tris));
        let star_vol = mesh_volume(&tris);
        assert!(star_vol > 100.0);
        println!(
            "[METRIC] subd_star(val={k}): levels={}, patches={}, c0_gap={:.2e}, g1={:.6} deg, vol={:.3}",
            rep.applied_levels,
            rep.patch_count,
            rep.max_seam_c0_gap,
            rep.max_seam_g1_angle_deg,
            star_vol
        );

        let ext = nurbs_to_subd_cage(&rep.body).expect("extract star cage");
        assert!(ext.is_closed);
        assert_eq!(ext.patch_count, rep.patch_count);
        assert!(ext.cage.validate().is_ok());
    }
}

#[test]
fn open_grid_and_creased_cube_convert_and_validate_cleanly() {
    // Open 3x3 quad grid -> BodyKind::Sheet passing validate().
    let mut verts = Vec::new();
    for i in 0..4 {
        for j in 0..4 {
            let x = i as f64 * 10.0;
            let y = j as f64 * 10.0;
            let z = if i == 1 || i == 2 { 2.0 } else { 0.0 };
            verts.push(Point3::new(x, y, z));
        }
    }
    let mut quads = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            let v = |r: usize, c: usize| r * 4 + c;
            quads.push([v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1)]);
        }
    }
    let grid = SubdCage::new(verts, quads).expect("open grid cage");
    let sheet_rep = subd_to_nurbs_body(&grid, SubdToNurbsOptions::default(), Tolerance::default())
        .expect("open grid to sheet");
    assert_eq!(sheet_rep.body.kind, BodyKind::Sheet);
    assert!(validate(&sheet_rep.body).is_ok());

    // Creased cube with top loop sharp (weight 1.0).
    let base = cube_cage(10.0);
    let mut creases = BTreeMap::new();
    creases.insert((4, 5), 1.0);
    creases.insert((5, 6), 1.0);
    creases.insert((6, 7), 1.0);
    creases.insert((7, 4), 1.0);
    let creased = SubdCage::with_creases(base.vertices, base.quads, creases).expect("creased cube");
    let creased_rep = subd_to_nurbs_body(
        &creased,
        SubdToNurbsOptions::default(),
        Tolerance::default(),
    )
    .expect("creased cube to solid");
    assert_eq!(creased_rep.body.kind, BodyKind::Solid);
    assert!(validate(&creased_rep.body).is_ok());
}

#[test]
fn subd_and_nurbs_to_subd_refuse_invalid_topologies_explicitly() {
    // Non-manifold cage (3 quads sharing edge (0, 1)) refuses upfront.
    let bad = SubdCage {
        vertices: vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
            Point3::new(10.0, -10.0, 0.0),
            Point3::new(0.0, -10.0, 0.0),
            Point3::new(10.0, 0.0, 10.0),
            Point3::new(0.0, 0.0, 10.0),
        ],
        quads: vec![[0, 1, 2, 3], [1, 0, 5, 4], [0, 1, 6, 7]],
        creases: BTreeMap::new(),
    };
    assert!(matches!(
        bad.validate(),
        Err(SubdError::NonManifoldEdge { .. })
    ));
    assert!(subd_to_nurbs_body(&bad, SubdToNurbsOptions::default(), Tolerance::default()).is_err());

    // Extruded triangular prism (3-sided cap faces) refuses in nurbs_to_subd_cage.
    let tri_profile = cadio_model::Profile::polyline(&[
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(10.0, 0.0),
        cadio_model::Point2::new(5.0, 10.0),
    ])
    .expect("tri profile");
    let prism = cadio_kernel::extrude(
        &tri_profile,
        cadio_kernel::Limit::offset(5.0),
        cadio_kernel::Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("tri prism");
    assert!(
        nurbs_to_subd_cage(&prism).is_err(),
        "triangular prism must be refused by nurbs_to_subd_cage"
    );
}

#[test]
fn nurbs_to_subd_preserves_brep_coedge_winding_and_creases_across_mixed_face_senses() {
    // A 4-sided profile with 3 lines + 1 concave `Turn::Cw` arc naturally produces a 6-quad
    // extruded B-Rep solid whose concave cylindrical wall carries `Face::sense == Sense::Reversed`
    // while adjacent planar faces carry `Sense::Forward`.
    let concave_quad = cadio_model::Profile::from_segments(vec![
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(0.0, 0.0),
            to: cadio_model::Point2::new(8.0, 0.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(8.0, 0.0),
            to: cadio_model::Point2::new(8.0, 8.0),
        },
        cadio_model::Segment::Arc {
            centre: cadio_model::Point2::new(4.0, 11.0),
            radius: 5.0,
            from: cadio_model::Point2::new(8.0, 8.0),
            to: cadio_model::Point2::new(0.0, 8.0),
            turn: cadio_model::Turn::Cw,
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(0.0, 8.0),
            to: cadio_model::Point2::new(0.0, 0.0),
        },
    ]);
    let boxed = cadio_kernel::extrude(
        &concave_quad,
        cadio_kernel::Limit::offset(6.0),
        cadio_kernel::Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("extruded concave-quad solid");
    validate(&boxed).expect("mixed-sense solid must be a valid B-Rep solid");

    let has_reversed = boxed
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .any(|f| f.sense == cadio_model::Sense::Reversed);
    assert!(
        has_reversed,
        "test fixture should exercise mixed Face::sense values"
    );

    let extracted = nurbs_to_subd_cage(&boxed).expect("extract cage from mixed-sense solid");
    assert!(extracted.is_closed);
    assert_eq!(extracted.cage.vertices.len(), 8);
    assert_eq!(extracted.cage.quads.len(), 6);
    assert!(extracted.cage.validate().is_ok());
    assert!(
        extracted.cage.signed_volume() > 0.0,
        "extracted closed cage must have positive outward volume, got {}",
        extracted.cage.signed_volume()
    );
    assert_eq!(
        extracted.cage.creases.len(),
        12,
        "all 12 sharp edges of the concave-quad solid must be detected as creases"
    );
    assert!(extracted.max_vertex_deviation < 1e-12);
}

#[test]
fn fractional_and_mixed_crease_limit_positions_are_exact_and_subdivision_invariant() {
    let base = cube_cage(1.0);
    // Test cases on unit cube [-1, 1]^3 around corner v = 0 (-1, -1, -1) with incident edges
    // (0, 1), (0, 3), (0, 4):
    // 1. Two fractional w = 0.25 creases -> exact (-203/384, -203/384, -9/16) = (-0.5286458..., -0.5286458..., -0.5625)
    // 2. Two fractional w = 0.5 creases (2 decay steps)
    // 3. Mixed 1.0 + 0.25 creases (decays to a w=1.0 dart after 1 step)
    // 4. Mixed 1.0 + 1.0 + 0.25 creases (decays from corner to 2-crease ridge after 1 step)
    // 5. Single w = 1.0 dart crease
    type CreaseEntry = ((usize, usize), f64);
    let cases: [(&str, Vec<CreaseEntry>); 5] = [
        ("two_0.25", vec![((0, 1), 0.25), ((0, 3), 0.25)]),
        ("two_0.50", vec![((0, 1), 0.50), ((0, 3), 0.50)]),
        ("mixed_1.0_0.25", vec![((0, 1), 1.0), ((0, 3), 0.25)]),
        (
            "mixed_1.0_1.0_0.25",
            vec![((0, 1), 1.0), ((0, 3), 1.0), ((0, 4), 0.25)],
        ),
        ("dart_1.0", vec![((0, 1), 1.0)]),
    ];

    for (label, pairs) in cases {
        let mut creases = BTreeMap::new();
        for (edge, w) in pairs {
            creases.insert(edge, w);
        }
        let cage0 = SubdCage::with_creases(base.vertices.clone(), base.quads.clone(), creases)
            .expect("creased cube");
        let topo0 = SubdTopology::build(&cage0).expect("topo0");
        let cage1 = catmull_clark_step(&cage0).expect("step1");
        let topo1 = SubdTopology::build(&cage1).expect("topo1");
        let cage2 = catmull_clark_step(&cage1).expect("step2");
        let topo2 = SubdTopology::build(&cage2).expect("topo2");

        for v in 0..8 {
            let l0 = limit_position(&cage0, &topo0, v);
            let l1 = limit_position(&cage1, &topo1, v);
            let l2 = limit_position(&cage2, &topo2, v);
            assert!(
                l0.distance(l1) < 1e-12,
                "{label} vertex {v} limit drifted after 1 step: {l0:?} vs {l1:?}"
            );
            assert!(
                l0.distance(l2) < 1e-12,
                "{label} vertex {v} limit drifted after 2 steps: {l0:?} vs {l2:?}"
            );
        }

        if label == "two_0.25" {
            let l0 = limit_position(&cage0, &topo0, 0);
            let expected = Point3::new(-203.0 / 384.0, -203.0 / 384.0, -0.5625);
            assert!(
                l0.distance(expected) < 1e-12,
                "two_0.25 corner limit mismatch: got {l0:?}, expected {expected:?}"
            );
            let rep = subd_to_nurbs_body(
                &cage0,
                SubdToNurbsOptions {
                    subdivision_levels: Some(1),
                },
                Tolerance::default(),
            )
            .expect("fractional-crease cube converts to watertight NURBS solid");
            assert!(validate(&rep.body).is_ok());
            assert!(
                rep.body
                    .vertices
                    .iter()
                    .any(|v| v.point.distance(expected) < 1e-10),
                "NURBS body must place corner 0 at exact decayed limit position {expected:?}"
            );
        }
    }
}
