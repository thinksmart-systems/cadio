//! Closed-form, NURBS, determinism, singularity, and negative-control tests
//! for `cadio_kernel::curvature_comb`.

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, TAU};

use cadio_kernel::curvature_comb::{
    CombStrandKind, CurvatureCombOptions, CurvatureMetric, sample_body_comb, sample_edge_comb,
    sample_face_comb,
};
use cadio_kernel::{KernelError, Limit, extrude};
use cadio_model::{
    Body, BodyKind, CurveDef, CurveRef, Domain, Edge, EntityId, Face, NurbsCurve, NurbsSurface,
    Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

#[path = "fixtures/segmented_ball.rs"]
mod segmented_ball;

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn single_edge_body(curve: CurveDef) -> (Body, EntityId) {
    let start = curve.point_at(0.0);
    let end = curve.point_at(1.0);
    let edge_id = EntityId::new(10);
    let body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: Vec::new(),
        vertices: vec![
            Vertex {
                id: EntityId::new(2),
                point: start,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: EntityId::new(3),
                point: end,
                tolerance: Tolerance::default(),
            },
        ],
        edges: vec![Edge {
            id: edge_id,
            curve: CurveRef(0),
            vertices: [EntityId::new(2), EntityId::new(3)],
            tolerance: Tolerance::default(),
        }],
        surfaces: Vec::new(),
        curves: vec![curve],
        tolerance: Tolerance::default(),
    };
    (body, edge_id)
}

fn single_face_body(surface: SurfaceDef, domain: Domain, sense: Sense) -> (Body, EntityId) {
    let face_id = EntityId::new(20);
    let body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: face_id,
                surface: SurfaceRef(0),
                sense,
                loops: Vec::new(),
                domain: Some(domain),
                tolerance: Tolerance::default(),
            }],
        }],
        vertices: Vec::new(),
        edges: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
    };
    (body, face_id)
}

#[test]
fn analytic_cylinder_sphere_and_plane_match_closed_form_curvatures() {
    let radius = 10.0;

    // 1. Cylinder of radius R = 10.0 mm (extruded circle):
    //    K == 0.0, |H| == 0.05 (1 / 2R), principal magnitudes {0.0, 0.1}, planar caps == 0.
    let cylinder = extrude(
        &Profile::circle(radius),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("extrude cylinder");

    let wall_face = cylinder.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                cylinder.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .expect("cylindrical wall face");
    let cap_face = cylinder.shells[0]
        .faces
        .iter()
        .find(|f| matches!(cylinder.surface(f.surface), Some(SurfaceDef::Plane { .. })))
        .expect("planar cap face");

    let mean_opts = CurvatureCombOptions {
        metric: CurvatureMetric::Mean,
        samples: 24,
        iso_curves: 4,
        scale: 10.0,
        include_faces: true,
        include_edges: false,
    };

    let wall_comb = sample_face_comb(&cylinder, wall_face.id, &mean_opts).expect("cylinder comb");
    assert!(wall_comb.sample_count() > 0);
    assert_eq!(wall_comb.skipped_singularities, 0);
    for sample in wall_comb.strands.iter().flat_map(|s| &s.samples) {
        let sc = sample.surface_curvature.expect("surface curvature");
        assert!(sc.gaussian.abs() <= 1e-9, "cylinder K={}", sc.gaussian);
        assert!(
            (sc.mean.abs() - 0.05).abs() <= 1e-9,
            "cylinder |H|={} expected 0.05",
            sc.mean.abs()
        );
        let mut mags = [sc.principal[0].abs(), sc.principal[1].abs()];
        mags.sort_by(f64::total_cmp);
        assert!(mags[0] <= 1e-9, "cylinder min principal mag={}", mags[0]);
        assert!(
            (mags[1] - 0.1).abs() <= 1e-9,
            "cylinder max principal mag={}",
            mags[1]
        );
        assert!(
            (sample.quill_length() - 0.05 * mean_opts.scale).abs() <= 1e-9,
            "quill length {} vs expected 0.5",
            sample.quill_length()
        );
        // Outward normal on convex cylinder points radially away from Z axis.
        let radial = Vector3::new(sample.point.x, sample.point.y, 0.0)
            .normalized()
            .expect("radial");
        assert!(
            sample.normal.dot(radial) > 1.0 - 1e-9,
            "quill must orient outward"
        );
    }

    // Planar cap reports identically zero curvature and zero-length quills.
    let cap_comb = sample_face_comb(&cylinder, cap_face.id, &mean_opts).expect("plane comb");
    assert!(cap_comb.sample_count() > 0);
    assert_eq!(cap_comb.non_zero_quill_count(), 0);
    for sample in cap_comb.strands.iter().flat_map(|s| &s.samples) {
        let sc = sample.surface_curvature.expect("surface curvature");
        assert_eq!(sc.gaussian, 0.0);
        assert_eq!(sc.mean, 0.0);
        assert_eq!(sc.principal, [0.0, 0.0]);
        assert_eq!(sample.curvature, 0.0);
        assert_eq!(sample.quill_end, sample.point);
    }

    // 2. Sphere of radius R = 10.0 mm (two hemispheres including both poles):
    //    K == 0.01 (1 / R^2), |H| == 0.1 (1 / R), poles skipped cleanly without NaN/Inf.
    let sphere = segmented_ball::ball(radius);
    let gauss_opts = CurvatureCombOptions {
        metric: CurvatureMetric::Gaussian,
        samples: 17,
        iso_curves: 4,
        scale: 10.0,
        include_faces: true,
        include_edges: false,
    };
    let sphere_comb = sample_body_comb(&sphere, &gauss_opts, None).expect("sphere comb");
    assert!(sphere_comb.sample_count() > 0);
    assert!(
        sphere_comb.skipped_singularities > 0,
        "sphere poles must be detected and skipped cleanly"
    );
    for sample in sphere_comb.strands.iter().flat_map(|s| &s.samples) {
        assert!(sample.point.x.is_finite() && sample.quill_end.z.is_finite());
        let sc = sample.surface_curvature.expect("surface curvature");
        assert!(
            (sc.gaussian - 0.01).abs() <= 1e-9,
            "sphere K={} expected 0.01",
            sc.gaussian
        );
        assert!(
            (sc.mean.abs() - 0.1).abs() <= 1e-9,
            "sphere |H|={} expected 0.1",
            sc.mean.abs()
        );
        assert!((sample.quill_length() - 0.01 * gauss_opts.scale).abs() <= 1e-9);
    }
}

#[test]
fn reversed_face_sense_flips_outward_normal_and_signed_mean_curvature() {
    let radius = 8.0;
    let surface = SurfaceDef::cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let domain = Domain::new(0.0, TAU, 0.0, 10.0);
    let (fwd_body, fwd_id) = single_face_body(surface.clone(), domain, Sense::Forward);
    let (rev_body, rev_id) = single_face_body(surface, domain, Sense::Reversed);

    let opts = CurvatureCombOptions {
        metric: CurvatureMetric::Mean,
        samples: 12,
        iso_curves: 2,
        scale: 5.0,
        include_faces: true,
        include_edges: false,
    };
    let fwd = sample_face_comb(&fwd_body, fwd_id, &opts).expect("forward");
    let rev = sample_face_comb(&rev_body, rev_id, &opts).expect("reversed");
    assert_eq!(fwd.sample_count(), rev.sample_count());
    for (s_f, s_r) in fwd
        .strands
        .iter()
        .flat_map(|s| &s.samples)
        .zip(rev.strands.iter().flat_map(|s| &s.samples))
    {
        assert!((s_f.normal.dot(s_r.normal) + 1.0).abs() <= 1e-12);
        assert!((s_f.curvature + s_r.curvature).abs() <= 1e-12);
        assert!((s_f.quill_length() - s_r.quill_length()).abs() <= 1e-12);
    }
}

#[test]
fn analytic_edges_match_closed_form_circle_ellipse_and_line() {
    let opts = CurvatureCombOptions {
        metric: CurvatureMetric::Mean,
        samples: 16,
        iso_curves: 2,
        scale: 4.0,
        include_faces: false,
        include_edges: true,
    };

    // Circle of radius R = 5.0 -> kappa == 0.2, principal normal toward centre.
    let radius = 5.0;
    let centre = point(1.0, 2.0, 3.0);
    let (circle_body, circle_edge) = single_edge_body(CurveDef::circle(
        centre,
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    ));
    let circle_comb = sample_edge_comb(&circle_body, circle_edge, &opts).expect("circle edge");
    assert_eq!(circle_comb.strands.len(), 1);
    assert_eq!(circle_comb.strands[0].kind, CombStrandKind::Edge);
    assert_eq!(circle_comb.strands[0].samples.len(), 16);
    for sample in &circle_comb.strands[0].samples {
        assert!((sample.curvature - 0.2).abs() <= 1e-12);
        assert!((sample.quill_length() - 0.8).abs() <= 1e-12);
        let to_centre = (centre - sample.point).normalized().expect("to centre");
        assert!(sample.normal.dot(to_centre) > 1.0 - 1e-12);
    }

    // Ellipse (a = 6.0, b = 3.0): at t = 0 (major vertex) kappa = a / b^2 = 6/9 = 2/3;
    // at t = 0.25 (minor vertex) kappa = b / a^2 = 3/36 = 1/12.
    let (ellipse_body, ellipse_edge) = single_edge_body(CurveDef::ellipse(
        point(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        6.0,
        3.0,
    ));
    let ellipse_opts = CurvatureCombOptions { samples: 5, ..opts };
    let ellipse_comb =
        sample_edge_comb(&ellipse_body, ellipse_edge, &ellipse_opts).expect("ellipse edge");
    let samples = &ellipse_comb.strands[0].samples;
    assert!((samples[0].curvature - (6.0 / 9.0)).abs() <= 1e-12);
    assert!((samples[1].curvature - (3.0 / 36.0)).abs() <= 1e-12);

    // Line -> identically zero curvature and zero-length quills.
    let (line_body, line_edge) =
        single_edge_body(CurveDef::line(point(0.0, 0.0, 0.0), point(10.0, 0.0, 0.0)));
    let line_comb = sample_edge_comb(&line_body, line_edge, &opts).expect("line edge");
    assert_eq!(line_comb.non_zero_quill_count(), 0);
    for sample in &line_comb.strands[0].samples {
        assert_eq!(sample.curvature, 0.0);
        assert_eq!(sample.quill_end, sample.point);
    }
}

#[test]
fn freeform_nurbs_edge_and_surface_are_finite_smooth_and_bit_identical() {
    // Cubic NURBS curve with inflection-free bend in XY.
    let nurbs_curve = NurbsCurve::new(
        3,
        vec![
            point(0.0, 0.0, 0.0),
            point(4.0, 6.0, 0.0),
            point(10.0, 6.0, 0.0),
            point(14.0, 0.0, 0.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("cubic nurbs curve");
    let (curve_body, edge_id) = single_edge_body(CurveDef::Nurbs(nurbs_curve));

    let edge_opts = CurvatureCombOptions {
        metric: CurvatureMetric::Mean,
        samples: 32,
        iso_curves: 4,
        scale: 5.0,
        include_faces: false,
        include_edges: true,
    };
    let run_a = sample_edge_comb(&curve_body, edge_id, &edge_opts).expect("nurbs edge A");
    let run_b = sample_edge_comb(&curve_body, edge_id, &edge_opts).expect("nurbs edge B");
    assert_eq!(run_a, run_b, "K0 bit-identical determinism on NURBS edge");
    assert_eq!(run_a.sample_count(), 32);
    assert!(run_a.non_zero_quill_count() >= 30);
    for s in run_a.strands.iter().flat_map(|st| &st.samples) {
        assert!(s.point.x.is_finite() && s.quill_end.y.is_finite() && s.curvature.is_finite());
        assert!(s.curvature > 0.0);
    }

    // Smooth curved bicubic-like NURBS dome surface (degree 2 x 2).
    let nurbs_surface = NurbsSurface::new(
        2,
        2,
        vec![
            vec![
                point(0.0, 0.0, 0.0),
                point(0.0, 5.0, 2.0),
                point(0.0, 10.0, 0.0),
            ],
            vec![
                point(5.0, 0.0, 2.0),
                point(5.0, 5.0, 4.0),
                point(5.0, 10.0, 2.0),
            ],
            vec![
                point(10.0, 0.0, 0.0),
                point(10.0, 5.0, 2.0),
                point(10.0, 10.0, 0.0),
            ],
        ],
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("nurbs dome");
    let (surf_body, face_id) = single_face_body(
        SurfaceDef::nurbs(nurbs_surface),
        Domain::new(0.0, 1.0, 0.0, 1.0),
        Sense::Forward,
    );
    let surf_opts = CurvatureCombOptions {
        metric: CurvatureMetric::Mean,
        samples: 32,
        iso_curves: 4,
        scale: 10.0,
        include_faces: true,
        include_edges: false,
    };
    let s_run_a = sample_face_comb(&surf_body, face_id, &surf_opts).expect("nurbs surf A");
    let s_run_b = sample_face_comb(&surf_body, face_id, &surf_opts).expect("nurbs surf B");
    assert_eq!(
        s_run_a, s_run_b,
        "K0 bit-identical determinism on NURBS face"
    );
    assert_eq!(s_run_a.skipped_singularities, 0);
    assert!(s_run_a.non_zero_quill_count() > 0);
    for s in s_run_a.strands.iter().flat_map(|st| &st.samples) {
        assert!(s.point.x.is_finite() && s.quill_end.z.is_finite() && s.curvature.is_finite());
        assert!((s.quill_length() - s.curvature.abs() * surf_opts.scale).abs() <= 1e-9);
    }
}

#[test]
fn invalid_parameters_and_missing_entities_refuse_explicitly_and_sphere_poles_skip_cleanly() {
    let cylinder = extrude(
        &Profile::circle(10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");

    // samples < 2
    assert!(matches!(
        sample_body_comb(
            &cylinder,
            &CurvatureCombOptions {
                samples: 1,
                ..Default::default()
            },
            None,
        ),
        Err(KernelError::Degenerate { what }) if what.contains("samples")
    ));

    // non-positive and non-finite scale
    for bad_scale in [0.0, -2.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            sample_body_comb(
                &cylinder,
                &CurvatureCombOptions {
                    scale: bad_scale,
                    ..Default::default()
                },
                None,
            ),
            Err(KernelError::Degenerate { what }) if what.contains("scale")
        ));
    }

    // Missing entity IDs
    let bogus = EntityId::new(999_999);
    assert!(matches!(
        sample_face_comb(&cylinder, bogus, &CurvatureCombOptions::default()),
        Err(KernelError::Degenerate { what }) if what.contains("face")
    ));
    assert!(matches!(
        sample_edge_comb(&cylinder, bogus, &CurvatureCombOptions::default()),
        Err(KernelError::Degenerate { what }) if what.contains("edge")
    ));
    let mut filter = BTreeSet::new();
    filter.insert(bogus);
    assert!(matches!(
        sample_body_comb(&cylinder, &CurvatureCombOptions::default(), Some(&filter)),
        Err(KernelError::Degenerate { what }) if what.contains("entity")
    ));

    // Untrimmed sphere face spanning both poles [-pi/2, +pi/2] skips poles cleanly with zero NaN/Inf.
    let (pole_sphere, pole_face) = single_face_body(
        SurfaceDef::sphere(point(0.0, 0.0, 0.0), 10.0),
        Domain::new(0.0, TAU, -FRAC_PI_2, FRAC_PI_2),
        Sense::Forward,
    );
    let pole_comb = sample_face_comb(
        &pole_sphere,
        pole_face,
        &CurvatureCombOptions {
            metric: CurvatureMetric::Mean,
            samples: 11,
            iso_curves: 3,
            scale: 10.0,
            include_faces: true,
            include_edges: false,
        },
    )
    .expect("pole sphere");
    assert_eq!(
        pole_comb.skipped_singularities, 6,
        "3 iso-V meridians x 2 poles = 6 skipped singularities"
    );
    for sample in pole_comb.strands.iter().flat_map(|s| &s.samples) {
        assert!(
            sample.point.x.is_finite() && sample.point.y.is_finite() && sample.point.z.is_finite()
        );
        assert!(
            sample.quill_end.x.is_finite()
                && sample.quill_end.y.is_finite()
                && sample.quill_end.z.is_finite()
        );
        assert!(sample.curvature.is_finite());
    }
}
