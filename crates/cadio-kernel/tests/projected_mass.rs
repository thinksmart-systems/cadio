//! A measured face can use a small part of an unbounded support.
#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{NurbsSurface, Point3, Profile, SurfaceDef, Tolerance};

fn box_with_support(z: f64) -> cadio_model::Body {
    let limit = Limit::offset(1.);
    let mut body = extrude(
        &Profile::rectangle(8., 4.),
        limit,
        limit,
        Tolerance::default(),
    )
    .expect("a rectangular solid");
    // The top is carried on a larger sheet. The small separation is within
    // its stated fit, though the trim is not an exact curve on that sheet.
    let face = body.shells[0]
        .faces
        .iter_mut()
        .find(
            |f| matches!(&body.surfaces[f.surface.0],SurfaceDef::Plane{origin,..} if origin.z>0.99),
        )
        .expect("the upper plane");
    for edge in &mut face.loops[0].coedges {
        edge.pcurve = None;
    }
    let tol = Tolerance::stated(0.001, 1e-9, 0.01).expect("a stated fit");
    body.tolerance = tol;
    face.tolerance = tol;
    for edge in &mut body.edges {
        edge.tolerance = tol;
    }
    for vertex in &mut body.vertices {
        vertex.tolerance = tol;
    }
    body.surfaces[face.surface.0] = SurfaceDef::Nurbs(Box::new(NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: [-9., -8., 8., 9.]
            .into_iter()
            .map(|x| vec![Point3::new(x, -4., z), Point3::new(x, 4., z)])
            .collect(),
        weights: vec![vec![1.; 2]; 4],
        knots_u: vec![2., 2., 2.131, 2.132, 6., 6.],
        knots_v: vec![3., 3., 9., 9.],
    }));
    body
}

#[test]
fn a_fitted_boundary_uses_only_the_covered_part_of_a_regular_patch() {
    let body = box_with_support(1.0002);
    let area = mass::try_area(&body).unwrap();
    assert!((area - 112.).abs() < 1e-6, "{area}");
    let volume = mass::try_volume(&body).unwrap();
    assert!((volume - 64.).abs() < 0.01, "{volume}");
}

#[test]
fn a_fitted_spatial_edge_does_not_move_a_verified_face_boundary() {
    use cadio_model::{CurveDef, NurbsCurve, NurbsCurve2, PCurve, Point2};

    let mut body = box_with_support(1.);
    for f in &mut body.shells[0].faces {
        f.tolerance = body.tolerance;
    }
    let top = body.shells[0]
        .faces
        .iter_mut()
        .find(|f| matches!(body.surfaces[f.surface.0], SurfaceDef::Nurbs(_)))
        .unwrap();
    let id = top.id;
    // The exact UV rectangle lies in the middle knot span of the support.
    // The shared 3D fit bows by 0.0005 mm, within its 0.001 mm tolerance.
    for side in &mut top.loops[0].coedges {
        let edge = body.edges.iter().find(|e| e.id == side.edge).unwrap();
        let curve = &mut body.curves[edge.curve.0];
        let p = curve.point_at(0.);
        let q = curve.point_at(1.);
        let uv =
            |p: Point3| Point2::new(2.131 + (p.x + 8.) * 0.001 / 16., 3. + (p.y + 4.) * 6. / 8.);
        side.pcurve = Some(PCurve::Nurbs2(
            NurbsCurve2::new(1, vec![uv(p), uv(q)], vec![1.; 2], vec![0., 0., 1., 1.]).unwrap(),
        ));
        if p.y > 0. && q.y > 0. {
            *curve = CurveDef::Nurbs(
                NurbsCurve::new(
                    2,
                    vec![p, Point3::new(0., 1.999, 1.), q],
                    vec![1.; 3],
                    vec![0., 0., 0., 1., 1., 1.],
                )
                .unwrap(),
            );
        }
    }
    cadio_kernel::validate::validate(&body).unwrap();
    let face = body.shells[0].faces.iter().find(|f| f.id == id).unwrap();
    let area = mass::face_area(&body, face).unwrap();
    assert!((area - 32.).abs() < 1e-7, "{area}");
}

#[test]
fn a_failed_projection_does_not_count_the_whole_support() {
    let body = box_with_support(2.);
    assert!(mass::try_volume(&body).is_err());
    assert!(mass::try_area(&body).is_err());
}

#[test]
fn a_strip_crossing_a_short_knot_interval_uses_each_local_jacobian() {
    let mut body = box_with_support(1.);
    for surface in &mut body.surfaces {
        let SurfaceDef::Nurbs(patch) = surface else {
            continue;
        };
        patch.knots_v = vec![3., 3., 4., 4.001, 9., 9.];
        for (row, weights) in patch.control.iter_mut().zip(&mut patch.weights) {
            let x = row[0].x;
            *row = [-4., -0.02, 0.01, 4.]
                .map(|y| Point3::new(x, y, 1.))
                .to_vec();
            *weights = vec![1.; 4];
        }
    }
    let area = mass::try_area(&body).unwrap();
    assert!((area - 112.).abs() < 1e-6, "{area}");
    let volume = mass::try_volume(&body).unwrap();
    assert!((volume - 64.).abs() < 1e-6, "{volume}");
}

fn circular_cap(radius: f64, tol: Tolerance) -> cadio_model::Body {
    let mut body = extrude(
        &Profile::circle(radius),
        Limit::offset(1.),
        Limit::offset(1.),
        tol,
    )
    .expect("circular stock");
    body.tolerance = tol;
    let face = body.shells[0]
        .faces
        .iter_mut()
        .find(
            |f| matches!(&body.surfaces[f.surface.0],SurfaceDef::Plane{origin,..} if origin.z>0.99),
        )
        .expect("top cap");
    face.tolerance = tol;
    for edge in &mut face.loops[0].coedges {
        edge.pcurve = None;
    }
    body.surfaces[face.surface.0] = SurfaceDef::Nurbs(Box::new(NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: [-12., 12.]
            .into_iter()
            .map(|x| vec![Point3::new(x, -12., 1.), Point3::new(x, 12., 1.)])
            .collect(),
        weights: vec![vec![1.; 2]; 2],
        knots_u: vec![0., 0., 1., 1.],
        knots_v: vec![0., 0., 1., 1.],
    }));
    body
}

#[test]
fn sampled_uv_vertices_do_not_turn_a_circular_rim_into_a_polygon() {
    use cadio_model::{NurbsCurve2, PCurve, Point2};
    let radius = 10.;
    let tol = Tolerance::stated(1e-7, 1e-9, 0.01).expect("tolerance");
    let disk = std::f64::consts::PI * radius * radius;
    // Keep the same 3D rim. The last case also splits just one of the
    // 32 chords, so all uniform probes still land on vertices.
    for (count, uneven) in [
        (31, false),
        (32, false),
        (33, false),
        (64, false),
        (96, false),
        (128, false),
        (32, true),
    ] {
        let mut body = circular_cap(radius, tol);
        let face = body.shells[0]
            .faces
            .iter_mut()
            .find(|f| matches!(body.surfaces[f.surface.0], SurfaceDef::Nurbs(_)))
            .expect("cap");
        for side in &mut face.loops[0].coedges {
            let edge = body
                .edges
                .iter()
                .find(|e| e.id == side.edge)
                .expect("rim edge");
            let curve = &body.curves[edge.curve.0];
            let samples = [0.]
                .into_iter()
                .chain(uneven.then_some(1. / 256.))
                .chain((1..=count).map(|i| f64::from(i) / f64::from(count)));
            let points: Vec<_> = samples
                .clone()
                .map(|t| {
                    let p = curve.point_at(t);
                    Point2::new((p.x + 12.) / 24., (p.y + 12.) / 24.)
                })
                .collect();
            let knots = [2.]
                .into_iter()
                .chain(samples.map(|t| 2. + 2. * t))
                .chain([4.])
                .collect();
            let weights = vec![1.; points.len()];
            side.pcurve = Some(PCurve::Nurbs2(
                NurbsCurve2::new(1, points, weights, knots).expect("sampled rim"),
            ));
        }
        let volume = mass::try_volume(&body).expect("volume");
        let area = mass::try_area(&body).expect("area");
        assert!(
            (volume - 2. * disk).abs() < disk * tol.linear(),
            "{count} intervals, uneven {uneven}, {volume}"
        );
        assert!(
            (area - 2. * disk - 4. * std::f64::consts::PI * radius).abs()
                < 2. * std::f64::consts::PI * radius * tol.linear(),
            "{count} intervals, uneven {uneven}, {area}"
        );
    }
}

#[test]
fn a_spatial_circle_converges_in_both_area_and_flux() {
    let radius = 10.;
    let disk = std::f64::consts::PI * radius * radius;
    let mut errors = Vec::new();
    for linear in [1e-3, 1e-7] {
        let tol = Tolerance::stated(linear, 1e-9, 0.01).unwrap();
        let body = circular_cap(radius, tol);
        let area = mass::try_area(&body).unwrap();
        let volume = mass::try_volume(&body).unwrap();
        let error = (area - 2. * disk - 4. * std::f64::consts::PI * radius).abs();
        errors.push((error, (volume - 2. * disk).abs()));
    }
    assert!(
        errors[1].0 < errors[0].0 && errors[1].1 < errors[0].1,
        "{errors:?}"
    );
    for ((area, volume), linear) in errors.into_iter().zip([1e-3, 1e-7]) {
        assert!(area < 2. * std::f64::consts::PI * radius * linear, "{area}");
        assert!(volume < disk * linear, "{volume}");
    }
}

#[test]
fn unequal_weights_do_not_move_a_planar_trim() {
    for weight in [1., 10., 100., 1000., 0.01] {
        let mut body = box_with_support(1.);
        let tol = Tolerance::for_scale(1.);
        body.tolerance = tol;
        for f in &mut body.shells[0].faces {
            f.tolerance = tol;
        }
        for surface in &mut body.surfaces {
            let SurfaceDef::Nurbs(patch) = surface else {
                continue;
            };
            patch.control = [-5., 5.]
                .map(|x| vec![Point3::new(x, -4., 1.), Point3::new(x, 4., 1.)])
                .to_vec();
            patch.knots_u = vec![0., 0., 1., 1.];
            patch.weights = vec![vec![1.; 2], vec![weight; 2]];
        }
        let area = mass::try_area(&body).unwrap();
        let volume = mass::try_volume(&body).unwrap();
        assert!((area - 112.).abs() < 1e-6, "{weight} {area}");
        assert!((volume - 64.).abs() < 1e-6, "{weight} {volume}");
    }
}

#[test]
fn a_fitted_corner_closes_at_the_shared_vertex_on_a_remote_support() {
    for (gap, reversed) in [(0.0005, false), (0.0005, true), (0.002, false)] {
        let mut body = box_with_support(1.);
        for surface in &mut body.surfaces {
            if let SurfaceDef::Nurbs(patch) = surface {
                patch.control = [-1000., 10.]
                    .map(|x| vec![Point3::new(x, -4., 1.), Point3::new(x, 4., 1.)])
                    .to_vec();
                patch.knots_u = vec![0., 0., 1., 1.];
                patch.weights = vec![vec![1.; 2]; 2];
            }
        }
        let line = body
            .curves
            .iter_mut()
            .find(|curve| {
                [0., 1.].into_iter().all(|t| {
                    let p = curve.point_at(t);
                    (p.x - 4.).abs() < 1e-9 && (p.z - 1.).abs() < 1e-9
                })
            })
            .unwrap();
        let start = line.point_at(0.);
        let shortened = line.point_at(1. - gap / 4.);
        *line = if reversed {
            cadio_model::CurveDef::line(shortened, start)
        } else {
            cadio_model::CurveDef::line(start, shortened)
        };
        if gap > body.tolerance.linear() {
            assert!(mass::try_area(&body).is_err());
            assert!(mass::try_volume(&body).is_err());
            continue;
        }
        let area = mass::try_area(&body).unwrap();
        let volume = mass::try_volume(&body).unwrap();
        assert!((area - 112.).abs() < 0.005, "{area}");
        assert!((volume - 64.).abs() < 0.005, "{volume}");
    }
}
