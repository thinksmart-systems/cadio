//! Full and partial-turn revolution tests, verifying Pappus volume/area, exact planar
//! end caps, watertight tessellation, and explicit angle/profile/plane refusals.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_kernel::revolve::{plane_for, revolve, revolve_angle};
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{KernelError, mass, pcurve};
use cadio_model::{Axis, Plane, Point2, Profile, Segment, SurfaceDef, Tolerance};

fn polygon(points: &[(f64, f64)]) -> Profile {
    let segments = (0..points.len())
        .map(|index| {
            let (from, to) = (points[index], points[(index + 1) % points.len()]);
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    Profile::from_segments(segments)
}

fn assert_pcurves_agree(body: &cadio_model::Body) {
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let surface = body.surface(face.surface).expect("face surface");
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let edge = body.edge(coedge.edge).expect("edge");
            let curve = body.curve(edge.curve).expect("curve");
            if let Some(pc) = &coedge.pcurve {
                assert!(
                    pcurve::agrees(surface, curve, pc, edge.tolerance.linear()),
                    "pcurve must agree with 3D curve"
                );
            }
        }
    }
}

#[test]
fn partial_turn_tube_matches_pappus_fraction_and_closes_watertightly() {
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let plane = plane_for(Axis::Z);
    let tol = Tolerance::default();

    // Profile area = 8.0, centroid r = 2.0, full volume = 2*pi * 16 = 32*pi.
    // Swept full area = 2*pi * (3+1) * 4 + 2*pi * (9-1) = 48*pi.
    let full_vol = TAU * 16.0;
    let full_swept_area = 48.0 * PI;
    let cap_area = 8.0;

    for angle in [FRAC_PI_2, PI, 1.5 * PI, -FRAC_PI_2, -0.75 * PI] {
        let body = revolve_angle(&profile, plane, Axis::Z, angle, tol).expect("partial tube");
        validate(&body).expect("partial tube validates");
        assert_pcurves_agree(&body);
        assert_eq!(
            (body.face_count(), body.edges.len(), body.vertices.len()),
            (6, 12, 8),
            "4 swept faces + 2 planar end caps, 12 edges, 8 vertices for angle {angle}"
        );

        let caps = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .filter(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Plane { .. })))
            .count();
        assert_eq!(caps, 4, "2 annulus sectors + 2 planar end caps");

        let frac = angle.abs() / TAU;
        let expected_vol = full_vol * frac;
        let expected_area = full_swept_area * frac + 2.0 * cap_area;
        let vol = mass::volume(&body);
        let area = mass::area(&body);
        assert!(
            (vol - expected_vol).abs() < 1e-9,
            "angle {angle}: vol {vol} vs {expected_vol}"
        );
        assert!(
            (area - expected_area).abs() < 1e-9,
            "angle {angle}: area {area} vs {expected_area}"
        );

        let mesh = tessellate(&body, tol).expect("partial tube mesh");
        assert!(is_closed(&mesh), "partial tube mesh must close for {angle}");
        let mvol = mesh_volume(&mesh);
        assert!(
            (mvol - expected_vol).abs() < expected_vol * 1e-2,
            "angle {angle}: mesh vol {mvol} vs {expected_vol}"
        );
    }
}

#[test]
fn partial_turn_frustum_uses_cone_and_matches_pappus_fraction() {
    let profile = polygon(&[(1.0, 0.0), (2.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let plane = plane_for(Axis::Z);
    let tol = Tolerance::default();

    // Profile area = 6.0, first moment = 32/3, full volume = 2*pi * 32/3.
    let full_vol = TAU * (32.0 / 3.0);
    let full_swept_area =
        PI * (4.0 - 1.0) + PI * (9.0 - 1.0) + TAU * 1.0 * 4.0 + PI * (2.0 + 3.0) * 17.0_f64.sqrt();
    let cap_area = 6.0;

    for angle in [PI / 3.0, 1.25 * PI, -2.0 * PI / 3.0] {
        let body = revolve_angle(&profile, plane, Axis::Z, angle, tol).expect("partial frustum");
        validate(&body).expect("partial frustum validates");
        assert_pcurves_agree(&body);
        assert_eq!(
            (body.face_count(), body.edges.len(), body.vertices.len()),
            (6, 12, 8)
        );
        assert!(
            body.surfaces
                .iter()
                .any(|s| matches!(s, SurfaceDef::Cone { .. })),
            "partial frustum retains exact analytic Cone"
        );

        let frac = angle.abs() / TAU;
        let expected_vol = full_vol * frac;
        let expected_area = full_swept_area * frac + 2.0 * cap_area;
        let vol = mass::volume(&body);
        let area = mass::area(&body);
        assert!(
            (vol - expected_vol).abs() < 1e-9,
            "angle {angle}: vol {vol} vs {expected_vol}"
        );
        assert!(
            (area - expected_area).abs() < 1e-9,
            "angle {angle}: area {area} vs {expected_area}"
        );

        let mesh = tessellate(&body, tol).expect("partial frustum mesh");
        assert!(is_closed(&mesh), "partial frustum mesh must close");
        let mvol = mesh_volume(&mesh);
        assert!(
            (mvol - expected_vol).abs() < expected_vol * 2e-2,
            "angle {angle}: mesh vol {mvol} vs {expected_vol}"
        );
    }
}

#[test]
fn partial_turn_l_profile_across_axes_and_full_turn_equivalence() {
    let l_prof = polygon(&[
        (1.0, 0.0),
        (2.0, 0.0),
        (2.0, 1.0),
        (3.0, 1.0),
        (3.0, 3.0),
        (1.0, 3.0),
    ]);
    let tol = Tolerance::default();
    let cap_area = 5.0;
    let full_vol = TAU * 9.5;
    let full_swept_area = PI * (4.0 - 1.0)
        + TAU * 2.0 * 1.0
        + PI * (9.0 - 4.0)
        + TAU * 3.0 * 2.0
        + PI * (9.0 - 1.0)
        + TAU * 1.0 * 3.0;

    // 1. L-profile partial turn about X, Y, Z.
    for axis in [Axis::X, Axis::Y, Axis::Z] {
        let angle = 0.75 * PI;
        let body =
            revolve_angle(&l_prof, plane_for(axis), axis, angle, tol).expect("partial L revolve");
        validate(&body).expect("partial L validates");
        assert_eq!(
            (body.face_count(), body.edges.len(), body.vertices.len()),
            (8, 18, 12)
        );
        let frac = angle / TAU;
        assert!((mass::volume(&body) - full_vol * frac).abs() < 1e-9);
        assert!((mass::area(&body) - (full_swept_area * frac + 2.0 * cap_area)).abs() < 1e-9);
        let mesh = tessellate(&body, tol).expect("partial L mesh");
        assert!(is_closed(&mesh));
    }

    // 2. Full turn +/-2*pi matches `revolve`.
    let ref_full = revolve(&l_prof, plane_for(Axis::Z), Axis::Z, tol).expect("full revolve");
    let pos_tau =
        revolve_angle(&l_prof, plane_for(Axis::Z), Axis::Z, TAU, tol).expect("+2pi revolve");
    let neg_tau =
        revolve_angle(&l_prof, plane_for(Axis::Z), Axis::Z, -TAU, tol).expect("-2pi revolve");
    assert_eq!(pos_tau.face_count(), ref_full.face_count());
    assert_eq!(neg_tau.face_count(), ref_full.face_count());
    assert!((mass::volume(&pos_tau) - mass::volume(&ref_full)).abs() < 1e-9);
    assert!((mass::volume(&neg_tau) - mass::volume(&ref_full)).abs() < 1e-9);

    // 3. Profile drawn on negative-x side of axis still orients caps outward cleanly.
    let neg_side = polygon(&[(-3.0, 0.0), (-1.0, 0.0), (-1.0, 4.0), (-3.0, 4.0)]);
    let neg_body = revolve_angle(&neg_side, plane_for(Axis::Z), Axis::Z, FRAC_PI_2, tol)
        .expect("neg-side partial");
    validate(&neg_body).expect("neg-side validates");
    let neg_mesh = tessellate(&neg_body, tol).expect("neg-side mesh");
    assert!(is_closed(&neg_mesh));
    assert!((mass::volume(&neg_body) - (TAU * 16.0 * 0.25)).abs() < 1e-9);
}

#[test]
fn revolve_angle_refuses_zero_overturn_self_intersecting_and_invalid_inputs() {
    let prof = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let plane = plane_for(Axis::Z);
    let tol = Tolerance::default();

    // Non-finite angles.
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, f64::NAN, tol),
        Err(KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, f64::INFINITY, tol),
        Err(KernelError::Degenerate { .. })
    ));

    // Zero / sub-tolerance angle.
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, 0.0, tol),
        Err(KernelError::Unsupported { .. })
    ));
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, 1e-12, tol),
        Err(KernelError::Unsupported { .. })
    ));
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, 1e-8, tol),
        Err(KernelError::Degenerate { .. })
    ));

    // Over-turn (> 2*pi).
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, TAU + 0.1, tol),
        Err(KernelError::Unsupported { .. })
    ));
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, -(TAU + 0.1), tol),
        Err(KernelError::Unsupported { .. })
    ));

    // Near-full-turn self-overlapping caps.
    assert!(matches!(
        revolve_angle(&prof, plane, Axis::Z, TAU - 1e-8, tol),
        Err(KernelError::Unsupported { .. })
    ));

    // Inherited profile & plane refusals remain intact.
    let touching = polygon(&[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
    assert!(matches!(
        revolve_angle(&touching, plane, Axis::Z, FRAC_PI_2, tol),
        Err(KernelError::Unsupported { .. })
    ));

    let crossing = polygon(&[(-1.0, 0.0), (2.0, 0.0), (2.0, 2.0), (-1.0, 2.0)]);
    assert!(matches!(
        revolve_angle(&crossing, plane, Axis::Z, FRAC_PI_2, tol),
        Err(KernelError::Unsupported { .. })
    ));

    let off_plane = Plane::xy();
    assert!(matches!(
        revolve_angle(&prof, off_plane, Axis::Z, FRAC_PI_2, tol),
        Err(KernelError::Unsupported { .. })
    ));
}

#[test]
fn a_shallow_cone_does_not_amplify_rim_fit_error_by_the_distance_to_its_apex() {
    use cadio_model::{CurveDef, NurbsCurve};
    // A quarter turn. The apex is 40 metres below a 40 mm radius rim.
    let profile = polygon(&[(10., 0.), (40., 0.), (40.004, 4.), (10., 4.)]);
    let tol = Tolerance::stated(0.0001, 1e-9, 0.001).unwrap();
    let mut body = revolve_angle(&profile, plane_for(Axis::Z), Axis::Z, FRAC_PI_2, tol).unwrap();
    let expected = PI * ((40. * 40. + 40. * 40.004 + 40.004 * 40.004) / 3. - 100.);
    assert!((mass::volume(&body) - expected).abs() < 1e-5);
    let area = mass::area(&body);
    let rim = body
        .curves
        .iter_mut()
        .find(|c| matches!(c,CurveDef::Circle{radius,..} if (*radius-40.).abs()<1e-8))
        .unwrap();
    let CurveDef::Circle { centre, .. } = *rim else {
        unreachable!()
    };
    let mid = rim.point_at(0.5) - centre;
    let w = 0.5_f64.sqrt();
    // A rational arc fitted to the same endpoints, with a small radial residual.
    *rim = CurveDef::Nurbs(NurbsCurve {
        degree: 2,
        control: vec![
            rim.point_at(0.),
            centre + mid * ((1. + 1e-6) / w),
            rim.point_at(1.),
        ],
        weights: vec![1., w, 1.],
        knots: vec![2., 2., 2., 7., 7., 7.],
    });
    // A STEP edge can carry just the spatial curve. Its rational parameter
    // does not advance at the angular speed of the former analytic arc.
    let edge = body
        .edges
        .iter()
        .find(|e| matches!(body.curve(e.curve), Some(CurveDef::Nurbs(_))))
        .unwrap()
        .id;
    for c in body.shells[0]
        .faces
        .iter_mut()
        .flat_map(|f| &mut f.loops)
        .flat_map(|l| &mut l.coedges)
    {
        if c.edge == edge {
            c.pcurve = None;
        }
    }
    validate(&body).unwrap();
    let volume = mass::try_volume(&body).unwrap();
    assert!((volume - expected).abs() < 0.01, "{volume} vs {expected}");
    assert!((mass::try_area(&body).unwrap() - area).abs() < 0.01);
}
