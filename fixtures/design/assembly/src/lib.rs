//! Two parts, with nothing placing them apart yet.

use cadio_design::Part;

pub fn frame() -> Part {
    Part::new("frame")
        .feature("wall", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .expect("one distinct id")
}

pub fn lid() -> Part {
    Part::new("lid")
        .feature("panel", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .expect("one distinct id")
}
