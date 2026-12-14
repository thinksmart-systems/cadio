//! A motor plate with a fixed nominal radial clearance. All lengths are in mm.
use cadio_design::Part;

pub fn document() -> Part {
    motor_plate(22.0)
}

pub fn motor_plate(pilot: f64) -> Part {
    let clearance = 0.20;
    let bore = pilot + 2.0 * clearance;
    let thickness = 6.0;
    Part::new("document")
        .box_named("f1", "Plate", 46.0, 46.0, thickness / 2.0, thickness / 2.0)
        .cut_hole("h2", "f1", bore / 2.0)
}
