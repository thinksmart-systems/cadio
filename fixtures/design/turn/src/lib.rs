//! The fixture project's design: two parts, one of them turned.
//!
//! The lid is placed twenty millimetres from the frame, and the fit says so. Turning the lid a
//! quarter of the way round costs nothing and changes nothing about its shape — but its corner
//! now reaches further than its side did, so the gap the rule measures shrinks.

use cadio_design::{Placement, Part, Rule, mm};

/// The frame, at the origin.
pub fn frame() -> Part {
    Part::new("frame")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 3.0, 3.0))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}

/// The lid, placed to the right of the frame. `turned(45.0)` is the edit the fixture's test
/// makes: the same part, facing another way.
pub fn lid() -> Part {
    Part::new("lid")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 3.0, 3.0))
        .expect("one distinct id")
        .placed(Placement::at(mm(80.0), mm(0.0), mm(0.0)))
        .rule(Rule::Fit {
            with: "frame",
            declared: mm(20.0),
            tolerance: mm(0.10),
        })
}
