//! The fixture project's design: a lid stacked above its frame.
//!
//! The lid lies flat twenty millimetres above the frame, so the fit and the clearance both hold.
//! `tilted(90.0)` stands it on its edge: its half-height becomes its half-depth, its underside
//! drops, and both measurements fail while the parts still keep their own space.

use cadio_design::{Placement, Part, Rule, mm};

/// The frame, at the origin.
pub fn frame() -> Part {
    Part::new("frame")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 3.0, 3.0))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}

/// The lid, stacked above the frame. `tilted(90.0)` is the edit the fixture's test makes.
pub fn lid() -> Part {
    Part::new("lid")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 3.0, 3.0))
        .expect("one distinct id")
        .placed(Placement::at(mm(0.0), mm(0.0), mm(26.0)))
        .rule(Rule::Fit {
            with: "frame",
            declared: mm(20.0),
            tolerance: mm(0.10),
        })
        .rule(Rule::Clearance {
            with: "frame",
            least: mm(5.0),
        })
}
