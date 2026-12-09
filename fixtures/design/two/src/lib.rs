//! The fixture project's design: one part with two boxes.
//!
//! Two statements, so a picked face has to name *its* statement rather than the part's first: the
//! wall is the base and the pad is a second box, and each is written on its own line.

use cadio_design::{Part, Rule, mm};

pub fn two() -> Part {
    Part::new("two")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 2.0, 2.0))
        .expect("one distinct id")
        .feature("pad", cadio_design::body_command(30.0, 20.0, 1.0, 3.0))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}
