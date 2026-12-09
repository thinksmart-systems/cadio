//! The fixture project's design: two parts placed 0.8 apart, and the fit between them.

use cadio_design::{Placement, Part, Rule, mm};

/// The frame, at the origin.
pub fn frame() -> Part {
    Part::new("frame")
        .feature("wall", cadio_design::body_command(120.0, 160.0, 0.75, 0.75))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}

/// The lid, placed to one side: its near face is 0.8 from the frame's far face.
pub fn lid() -> Part {
    Part::new("lid")
        .feature("wall", cadio_design::body_command(120.0, 160.0, 0.75, 0.75))
        .expect("one distinct id")
        .placed(Placement::at(mm(120.8), mm(0.0), mm(0.0)))
        .rule(Rule::Fit {
            with: "frame",
            declared: mm(0.8),
            tolerance: mm(0.05),
        })
}
