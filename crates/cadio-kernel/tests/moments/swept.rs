use super::*;
use cadio_kernel::loft::{SweepOptions, sweep_hollow_tube};
use cadio_model::{Body, CurveDef, NurbsCurve, SurfaceDef, Vector3};
use std::f64::consts::PI;

fn pipe(spine: CurveDef) -> Body {
    sweep_hollow_tube(
        3.,
        2.,
        &spine,
        SweepOptions::default(),
        Tolerance::default(),
    )
    .expect("closed annular sweep")
}

fn straight_pipe() -> Body {
    // A nonuniform speed on a straight spline exercises the same skin as a bent lead.
    let points = [0., 5., 20.].map(|z| Point3::new(0., 0., z));
    pipe(CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            points.to_vec(),
            vec![1.; 3],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .expect("quadratic spine"),
    ))
}

#[test]
fn a_swept_annulus_subtracts_the_bore_from_all_three_moments() {
    let body = straight_pipe();
    let mass = PI * (9. - 4.) * 20.;
    let axial = mass * (9. + 4.) / 2.;
    let across = axial / 2. + mass * 400. / 12.;
    for offset in [0., 100_000.] {
        let moved = body.translated([offset, -offset, offset]);
        let answer = mass::moments(&moved).expect("closed spline panels");
        let centre = Point3::new(offset, -offset, offset + 10.);
        assert!(answer.centroid.distance(centre) < 1e-8, "{answer:?}");
        for (i, diagonal) in [across, across, axial].into_iter().enumerate() {
            for j in 0..3 {
                let expected = if i == j { diagonal } else { 0. };
                assert!(
                    (answer.inertia[i][j] - expected).abs() < diagonal * 1e-7,
                    "{answer:?}"
                );
            }
        }
    }
}

#[test]
fn a_hollow_bend_balances_on_its_bisector_in_both_directions() {
    // Integrate the annulus weighted by distance R + x to the bend axis.
    // Its mean x² and z² are q. The two radial moments are R + q/R and R² + 3q.
    let radius = 40.;
    let angle = PI / 3.;
    let q = (9. + 4.) / 4.;
    let distance = (radius + q / radius) * (angle / 2.).sin() / (angle / 2.);
    let mass = PI * (9. - 4.) * radius * angle;
    let radial = radius * radius + 3. * q;
    let xx = radial * (1. + angle.sin() / angle) / 2. - distance * distance;
    let yy = radial * (1. - angle.sin() / angle) / 2.;
    for span in [angle, -angle] {
        let axis = Vector3::new(0., 0., 1.);
        let mid = CurveDef::angle_of(Point3::default(), axis, Point3::new(1., 0., 0.));
        let spine = CurveDef::arc(Point3::default(), axis, radius, mid - span / 2., span);
        let answer = mass::moments(&pipe(spine)).expect("curved tube");
        // The cubic skin interpolates stations on the ideal arc.
        assert!(
            answer.centroid.distance(Point3::new(distance, 0., 0.)) < 1e-5,
            "{answer:?}"
        );
        for (i, second) in [yy + q, xx + q, xx + yy].into_iter().enumerate() {
            let expected = mass * second;
            assert!(
                (answer.inertia[i][i] - expected).abs() < expected * 5e-6,
                "{answer:?}"
            );
        }
    }
}

#[test]
fn full_parameter_rectangles_cannot_hide_an_open_or_detached_wall() {
    let body = straight_pipe();
    let mut open = body.clone();
    open.shells[0].faces.pop();
    assert!(mass::moments(&open).is_err());

    let mut detached = body;
    let SurfaceDef::Nurbs(patch) = &mut detached.surfaces[0] else {
        panic!("spline wall")
    };
    for point in patch.control.iter_mut().flatten() {
        point.x += 0.1;
    }
    assert!(mass::moments(&detached).is_err());
    for face in &mut detached.shells[0].faces {
        face.domain = None;
    }
    assert!(mass::moments(&detached).is_err());
}

#[test]
fn a_short_knot_span_cannot_hide_the_wall_leaving_its_meridian() {
    let mut body = straight_pipe();
    let SurfaceDef::Nurbs(patch) = &mut body.surfaces[0] else {
        panic!("spline wall")
    };
    // Restate the straight longitudinal direction with two short knot spans.
    // The stored 3D meridians still coincide with the unmodified wall.
    patch.degree_v = 1;
    patch.knots_v = vec![0., 0., 1e-6, 2e-6, 1., 1.];
    for (row, weights) in patch.control.iter_mut().zip(&mut patch.weights) {
        let a = row[0];
        let along = *row.last().expect("far ring") - a;
        *row = [0., 1e-6, 2e-6, 1.].map(|v| a + along * v).to_vec();
        *weights = vec![weights[0]; 4];
    }
    patch.validate().expect("regular surface");
    mass::moments(&body).expect("the extra knots preserve the tube");
    let SurfaceDef::Nurbs(patch) = &mut body.surfaces[0] else {
        unreachable!()
    };
    patch.control[0][1].x += 0.1;
    assert!(mass::moments(&body).is_err());
}

#[test]
fn an_extended_support_does_not_add_material_outside_the_trim() {
    let mut body = straight_pipe();
    // Extend one wall past the end cap, preserving its original [0, 1] trim.
    let SurfaceDef::Nurbs(patch) = &mut body.surfaces[0] else {
        panic!("spline wall")
    };
    patch.degree_v = 1;
    patch.knots_v = vec![0., 0., 2., 2.];
    for (row, weights) in patch.control.iter_mut().zip(&mut patch.weights) {
        let start = row[0];
        let axis = *row.last().expect("far ring") - start;
        *row = vec![start, start + axis * 2.];
        *weights = vec![weights[0]; 2];
    }
    for face in &mut body.shells[0].faces {
        face.domain = None;
    }
    let centre = mass::centroid(&body).expect("trimmed pipe");
    assert!(
        centre.distance(Point3::new(0., 0., 10.)) < 1e-3,
        "{centre:?}"
    );
}
