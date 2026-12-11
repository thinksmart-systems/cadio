//! Export full turns of multi-segment profiles and transfer the resulting STEP products.
use std::{fs, process::Command};

use cadio_kernel::revolve;
use cadio_model::{Axis, Plane, Point2, Point3, Profile, Segment, Tolerance, Unit, Vector3};

#[test]
fn revolved_tapers_transfer_as_solids_with_their_analytical_volumes() {
    let plane = Plane::new(
        Point3::new(0., 0., 0.),
        Vector3::new(0., -1., 0.),
        Vector3::new(1., 0., 0.),
    );
    // Each volume is pi times the sum of the outer frustum contributions
    // h * (r0² + r0*r1 + r1²) / 3, minus the cylindrical bore contribution.
    let cases: [(&str, &[[f64; 2]], usize, f64); 4] = [
        (
            "double-taper",
            &[[2., 0.], [8., 0.], [11., 6.], [5., 14.], [2., 14.]],
            5,
            1026.,
        ),
        (
            "grooved-pulley",
            &[
                [3., 0.],
                [12., 0.],
                [12., 2.],
                [9., 5.],
                [12., 8.],
                [12., 10.],
                [3., 10.],
            ],
            7,
            1152.,
        ),
        (
            "frustum",
            &[[1., 0.], [10., 0.], [4., 15.], [1., 15.]],
            4,
            765.,
        ),
        (
            "steep-frustum",
            &[[0.8, 0.], [12., 0.], [1.2, 24.], [0.8, 24.]],
            4,
            1263.36,
        ),
    ];
    for (name, points, faces, coefficient) in cases {
        let segments = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| Segment::Line {
                from: Point2::new(a[0], a[1]),
                to: Point2::new(b[0], b[1]),
            })
            .collect();
        let body = revolve(
            &Profile::from_segments(segments),
            plane,
            Axis::Z,
            Tolerance::default(),
        )
        .unwrap();
        let volume = coefficient * std::f64::consts::PI;
        let path = std::env::temp_dir().join(format!("cadio-{name}-{}.step", std::process::id()));
        cadio_exchange::write_step(&path, &body, Unit::Millimetre).unwrap();
        let transferred = std::env::var_os("CADIO_STEP_READER").map(|reader| {
            Command::new(reader)
                .arg(&path)
                .arg(faces.to_string())
                .arg(volume.to_string())
                .status()
                .unwrap()
        });
        let imported = cadio_exchange::read_step(&path);
        fs::remove_file(path).unwrap();

        if let Some(status) = transferred {
            assert!(status.success(), "{name} must transfer as a valid solid");
        }
        let (imported, _) = imported.unwrap();
        cadio_kernel::validate::validate(&imported).unwrap();
        for surface in &imported.surfaces {
            if let cadio_model::SurfaceDef::Cone { slope, .. } = surface {
                assert!(
                    *slope > 0.0,
                    "{name}: expected a positive STEP cone semi-angle"
                );
            }
        }
        assert_eq!(imported.face_count(), faces);
        let actual = cadio_kernel::mass::volume(&imported);
        assert!(
            (actual - volume).abs() < 1e-5,
            "{name}: {actual} != {volume}"
        );
    }
}
