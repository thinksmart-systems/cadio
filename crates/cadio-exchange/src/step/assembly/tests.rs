use super::*;

fn sphere_frame(file: &Part21) -> ((Point3, Vector3, Vector3), f64) {
    file.surfaces
        .iter()
        .find_map(|(_, surface)| match surface {
            SurfaceEntity::Sphere { placement, radius } => {
                Some((file.frame_at(*placement, 1.).unwrap(), *radius))
            }
            _ => None,
        })
        .unwrap()
}

#[test]
fn a_whole_sphere_keeps_its_vertex_loop_at_a_pole_after_rotation() {
    let source = include_str!("../../../../../fixtures/exchange/vertex-loop-sphere.step");
    let (stock, _) = parse_step_with_report(source).unwrap();
    let body = stock
        .rotated_about(cadio_model::Axis::X, 63.)
        .translated([11., -9., 20.]);
    let text = step_text(&body, Unit::Millimetre).unwrap();
    let file = Part21::parse(&text).unwrap();
    let ((centre, axis, _), radius) = sphere_frame(&file);
    let vertex = file.vertex_loops.values().next().unwrap();
    let (_, point) = file.vertices.iter().find(|(id, _)| id == vertex).unwrap();
    let radial = file.point_at(*point, 1.).unwrap() - centre;
    assert!(radial.cross(axis).length() <= body.tolerance.linear());
    assert!((radial.length() - radius).abs() <= body.tolerance.linear());
}

#[test]
fn a_spherical_trim_uses_the_longitude_frame_stated_in_step() {
    let source = include_str!("../../../../../fixtures/exchange/spherical-end.step");
    let (stock, _) = parse_step_with_report(source).unwrap();
    for turn in [-90., 90.] {
        let mut body = stock.rotated_about(cadio_model::Axis::X, turn);
        cadio_kernel::pcurve::fill_pcurves(&mut body);
        let text = step_text(&body, Unit::Millimetre).unwrap();
        let file = Part21::parse(&text).unwrap();
        let ((origin, axis, x), radius) = sphere_frame(&file);
        let (back, _) = parse_step_with_report(&text).unwrap();
        let face = back.shells[0]
            .faces
            .iter()
            .find(|f| matches!(back.surface(f.surface), Some(SurfaceDef::Sphere { .. })))
            .unwrap();
        let coedge = &face.loops[0].coedges[0];
        let edge = back.edge(coedge.edge).unwrap();
        let curve = back.curve(edge.curve).unwrap();
        let trim = coedge
            .pcurve
            .as_ref()
            .expect("a latitude has an exact parameter line");
        for t in [0., 0.125, 0.25, 0.625, 1.] {
            let uv = trim.point_at(t);
            let radial = x * uv.x.cos() + axis.cross(x) * uv.x.sin();
            let lifted = origin + (radial * uv.y.cos() + axis * uv.y.sin()) * radius;
            assert!(
                lifted.distance(curve.point_at(t)) <= edge.tolerance.linear(),
                "rotation {turn} at {t} missed by {}",
                lifted.distance(curve.point_at(t))
            );
        }
    }
}

#[test]
fn a_spherical_end_keeps_its_rim_on_a_latitude_across_step() {
    let source = include_str!("../../../../../fixtures/exchange/spherical-end.step");
    let (mut stock, _) = parse_step_with_report(source).unwrap();
    let text = step_text(&stock, Unit::Millimetre).unwrap();
    // Our own 3D trim reconstruction does not depend on the sphere chart.
    // Inspect the serialized frame as a reader reconstructing UV would.
    let part = Part21::parse(&text).unwrap();
    let pole = part
        .surfaces
        .iter()
        .find_map(|(_, surface)| match surface {
            SurfaceEntity::Sphere { placement, .. } => {
                Some(part.placement_at(*placement, 1.).unwrap().1)
            }
            _ => None,
        })
        .unwrap();
    assert!((pole.y.abs() - 1.).abs() < 1e-12);

    // A sampled trim agrees at its stations, but the interpolation
    // leaves the spatial circle. Omitting it must also free the frame.
    let cap = stock.shells[0]
        .faces
        .iter()
        .position(|face| matches!(stock.surfaces[face.surface.0], SurfaceDef::Sphere { .. }))
        .unwrap();
    let face = &stock.shells[0].faces[cap];
    let index = face.surface.0;
    let edge = stock.edge(face.loops[0].coedges[0].edge).unwrap();
    let circle = stock.curve(edge.curve).unwrap();
    let stations = (0..=4)
        .map(|i| {
            let point = circle.point_at(f64::from(i) / 4.);
            let (u, v) = cadio_kernel::pcurve::parameters(&stock.surfaces[index], point).unwrap();
            cadio_model::Point2::new(u, v)
        })
        .collect();
    let sampled = cadio_model::NurbsCurve2::new(
        1,
        stations,
        vec![1.; 5],
        vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
    )
    .unwrap();
    stock.shells[0].faces[cap].loops[0].coedges[0].pcurve = Some(PCurve::Nurbs2(sampled));
    assert_eq!(step_text(&stock, Unit::Millimetre).unwrap(), text);

    // A curve emitted in the original parameter space pins that chart.
    let face = &mut stock.shells[0].faces[cap];
    face.loops[0].coedges[0].pcurve = Some(cadio_model::PCurve::Line2 {
        from: cadio_model::Point2::new(0., 0.),
        to: cadio_model::Point2::new(1., 0.),
    });
    assert_eq!(
        spherical_trim_axes(&stock, &collect_edge_pcurves(&stock).unwrap())[&index],
        None
    );
}
