#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::Part;
use cadio_kernel::{mass::volume, validate::validate};
use std::f64::consts::PI;

#[test]
fn signed_partial_revolve_reaches_the_kernel() {
    let quarter = Part::new("quarter")
        .revolve_about("turn", "z", 90.0, 1.0, 3.0, 3.0, 4.0, None)
        .body()
        .expect("capped quarter turn");
    validate(&quarter).expect("quarter turn validates");
    assert_eq!(quarter.face_count(), 6);
    assert!((volume(&quarter) - 8.0 * PI).abs() < 1e-8);
}
