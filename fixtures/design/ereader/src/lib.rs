//! The fixture project's design: one part, and the rule the check answers.

use cadio_design::{Part, Rule, mm};

/// The plate whose wall the check measures. `below + above` is its thickness.
pub fn frame() -> Part {
    Part::new("frame")
        .feature("wall", cadio_design::body_command(120.0, 160.0, 0.6, 0.6))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}
