//! The corner's seam: the branch of the quartic that runs through one corner of a filleted box.

use cadio_kernel::fillet_four::corner_seam;
use cadio_model::Point3;

fn off_cylinder(origin: Point3, axis: cadio_model::Vector3, radius: f64, point: Point3) -> f64 {
    let offset = point - origin;
    let radial = offset - axis * offset.dot(axis);
    (radial.length() - radius).abs()
}

#[test]
fn the_corner_seam_lies_on_both_blends() {
    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let wall = h - r;
    for corner in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let seam = corner_seam(w, d, h, r, corner);
        assert!(!seam.is_empty(), "corner {corner:?} has a seam");
        for point in &seam {
            let x_axis = if corner.0 == 0.0 { r } else { w - r };
            let y_axis = if corner.1 == 0.0 { r } else { d - r };
            assert!(
                off_cylinder(
                    Point3::new(0.0, y_axis, wall),
                    cadio_model::Vector3::new(1.0, 0.0, 0.0),
                    r,
                    *point
                ) <= 1e-9,
                "corner {corner:?}: {point:?} is off the x-running blend"
            );
            assert!(
                off_cylinder(
                    Point3::new(x_axis, 0.0, wall),
                    cadio_model::Vector3::new(0.0, 1.0, 0.0),
                    r,
                    *point
                ) <= 1e-9,
                "corner {corner:?}: {point:?} is off the y-running blend"
            );
            assert!(point.z >= wall - 1e-9, "the seam is above the blends");
        }
        println!(
            "CORNER {corner:?}: {} points, first {:?}",
            seam.len(),
            seam.first()
        );
    }
}

#[test]
fn the_seams_length_converges_as_the_angles_refine() {
    // The quartic's arc length is an elliptic integral and this repository has no closed form
    // for it. What the number *is* is a chord sum, and what can be measured is that it converges
    // from below as the seam is sampled at more angles, with the steps shrinking.
    use cadio_kernel::fillet_four::{chord_length, corner_seam_sampled};
    let mut lengths = Vec::new();
    for samples in [64usize, 128, 256, 512] {
        let points = corner_seam_sampled(20.0, 10.0, 10.0, 2.0, (0.0, 0.0), samples);
        lengths.push((samples, points.len(), chord_length(&points)));
    }
    println!("SEAM {lengths:?}");
    for pair in lengths.windows(2) {
        assert!(
            pair[1].2 >= pair[0].2 - 1e-12,
            "a finer sample is never shorter: {pair:?}"
        );
    }
    let first_step = lengths[1].2 - lengths[0].2;
    let last_step = lengths[3].2 - lengths[2].2;
    assert!(first_step > last_step, "the steps shrink: {lengths:?}");
    // And the geometry scales with the radius: doubling r doubles the length.
    let unit = corner_seam_sampled(20.0, 10.0, 10.0, 1.0, (0.0, 0.0), 512);
    let double = corner_seam_sampled(20.0, 10.0, 10.0, 2.0, (0.0, 0.0), 512);
    let (small, large) = (chord_length(&unit), chord_length(&double));
    println!("SEAM r 1: {small:.6}, r 2: {large:.6}");
    assert!(
        (large - 2.0 * small).abs() < 1e-9,
        "a quartic scales with its cylinders"
    );
}
