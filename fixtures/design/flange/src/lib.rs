//! The fixture project's design: a plate with a boss and a bolt hole through both.
//!
//! The hole opens on the boss's top and runs out of the plate's bottom, so it crosses the plate's
//! top face on the way: one feature with two walls, not two features stacked. `profile`'s `at`
//! is what lets a tool sit at a height, and it is the number the blind variant moves.

use cadio_design::{Part, Rule, mm};
use cadio_model::commands::{
    BooleanParams, Command, CreateBodyParams, CreateProfileParams, ProfileArc,
};

/// A circle of `radius` about the vertical line through the origin, its plane `at` a height and
/// swept from `below` to `above` that plane.
fn disc(radius: f64, at: f64, below: f64, above: f64) -> Command {
    Command::CreateProfile(CreateProfileParams {
        points: vec![[radius, 0.0], [-radius, 0.0]],
        arcs: vec![
            ProfileArc {
                after: 0,
                through: [0.0, radius],
            },
            ProfileArc {
                after: 1,
                through: [0.0, -radius],
            },
        ],
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below,
        above,
        plane: Some("xy".to_owned()),
        at,
        name: None,
    })
}

fn boolean(a: &str, b: &str, operation: &str) -> Command {
    Command::Boolean(BooleanParams {
        a: a.to_owned(),
        b: b.to_owned(),
        operation: operation.to_owned(),
        fuzzy_tolerance: None,
        tools: Vec::new(),
    })
}

/// An 80 x 60 x 8 plate (±4 in z) with a radius-12 boss standing to 12, and a radius-3 bolt hole
/// from the boss's top to the plate's bottom.
pub fn flange() -> Part {
    Part::new("flange")
        .feature(
            "plate",
            Command::CreateBody(CreateBodyParams {
                width: 80.0,
                height: 60.0,
                below: 4.0,
                above: 4.0,
                name: None,
                plane: None,
            }),
        )
        .expect("one distinct id")
        // The boss's tool starts strictly inside the plate and reaches to 12: a rim at 4 and a
        // top at 12. Its material below the rim is inside the plate, where a union changes
        // nothing.
        .feature("boss", disc(12.0, 0.0, 3.0, 12.0))
        .expect("one distinct id")
        .feature("raised", boolean("flange/plate", "flange/boss", "union"))
        .expect("one distinct id")
        // The bolt hole: from below the plate to above the boss, so it passes both.
        .feature("hole", disc(3.0, 0.0, 5.0, 16.0))
        .expect("one distinct id")
        .feature(
            "drilled",
            boolean("flange/raised", "flange/hole", "difference"),
        )
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 60.0,
            density: Some(0.00124),
        })
}
