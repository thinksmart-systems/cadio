//! The quartic seam of two equal-radius cylinders, carried as the spline that fits it.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_exchange::{read_step, write_step};
use cadio_kernel::fillet_four_body;
use cadio_kernel::validate::validate;
use cadio_model::Unit;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-seam-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir.join(name)
}

fn fillet() -> (cadio_model::Body, Vec<cadio_model::CurveDef>) {
    let body = fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a body");
    let seams: Vec<_> = body
        .curves
        .iter()
        .filter(|curve| matches!(curve, cadio_model::CurveDef::CylinderSeam { .. }))
        .cloned()
        .collect();
    assert_eq!(seams.len(), 4, "the four top corners");
    (body, seams)
}

#[test]
fn the_seam_travels_as_the_spline_that_fits_it() {
    // The corner is the seam of two equal-radius cylinders: a quartic with no exact entity in this subset, which
    // the writer used to refuse. It is written as a clamped cubic B-spline fitted to it, and the reader reads the
    // spline back. The judge is the curve: every parameter of the seam sits on the spline that came back.
    let (body, seams) = fillet();
    let path = scratch("seam.step");
    write_step(&path, &body, Unit::Millimetre)
        .expect("the seam is written as the spline that fits it");
    let (back, _) = read_step(&path).expect("a file this writer wrote is a file this reader reads");
    validate(&back).expect("the body with fitted seams validates");

    let fitted: Vec<cadio_model::NurbsCurve> = back
        .curves
        .iter()
        .filter_map(|curve| match curve {
            cadio_model::CurveDef::Nurbs(spline) => Some(spline.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(fitted.len(), seams.len(), "one spline per seam");

    let mut worst = 0.0f64;
    for (spline, seam) in fitted.iter().zip(&seams) {
        for step in 0..=1_000 {
            let t = step as f64 / 1_000.0;
            worst = worst.max(spline.point_at(t).distance(seam.point_at(t)));
        }
    }
    assert!(
        worst <= body.tolerance.linear(),
        "every point of the seam is on the spline to the body's tolerance, but the worst is {worst:e}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_four_top_edge_fillet_round_trips_with_its_volume() {
    // The body round trip. Three defects stood between the writer and this: the mass integrator did not treat a
    // spline rim as a seam's rim, the writer stated a clockwise arc with the circle's own normal (so a quarter
    // turn came back as three), and the spline reader multiplied by the unit scale where every other point divides.
    let (body, _) = fillet();
    let before = cadio_kernel::mass::volume(&body);
    let path = scratch("fillet.step");
    write_step(&path, &body, Unit::Millimetre).expect("written");
    let (back, _) = read_step(&path).expect("read");
    validate(&back).expect("valid");
    let after = cadio_kernel::mass::volume(&back);
    assert!(
        (after - before).abs() <= before * 1e-6,
        "{before} before, {after} after"
    );
    let _ = std::fs::remove_file(&path);
}
