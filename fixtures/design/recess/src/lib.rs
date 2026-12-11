//! The fixture project's design: a boss with a recess cut into its top.
//!
//! The recess's rim lies on the boss's own top face rather than on the plate, which is what
//! `at` is for: the profile plane sits at that face's height, so the tool cuts there. Deepening
//! the recess past the plate's top face makes it one run of walls — a wall in the boss and a wall
//! in the plate, with the plate's top as the level between them — and its volume is the cylinder
//! from the boss's top down to the new floor.

use cadio_design::{Part, Rule, mm};
use cadio_model::commands::{
    BooleanParams, Command, CreateBodyParams, CreateProfileParams, ProfileArc,
};

/// A circle of `radius` about the vertical line through the origin, its plane `at` a height and
/// swept from `below` to `above` that plane.
fn disc(radius: f64, at: f64, below: f64, above: f64) -> Command {
    Command::CreateProfile(CreateProfileParams {
        projections: Vec::new(),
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

fn plate() -> Command {
    Command::CreateBody(CreateBodyParams {
        width: 60.0,
        height: 40.0,
        below: 3.0,
        above: 3.0,
        name: None,
        plane: None,
    })
}

fn cut(a: &str, b: &str) -> Command {
    Command::Boolean(BooleanParams {
        a: a.to_owned(),
        b: b.to_owned(),
        operation: "difference".to_owned(),
        fuzzy_tolerance: None,
        tools: Vec::new(),
    })
}

fn join(a: &str, b: &str) -> Command {
    Command::Boolean(BooleanParams {
        a: a.to_owned(),
        b: b.to_owned(),
        operation: "union".to_owned(),
        fuzzy_tolerance: None,
        tools: Vec::new(),
    })
}

pub fn recess() -> Part {
    Part::new("recess")
        .feature("plate", plate())
        .expect("one distinct id")
        // A radius-10 boss standing 7 above the plate's top face at 3: the tool reaches from
        // just inside the plate to 10.
        .feature("boss", disc(10.0, 5.0, 5.5, 5.0))
        .expect("one distinct id")
        .feature("raised", join("recess/plate", "recess/boss"))
        .expect("one distinct id")
        // A recess in the boss's top: its plane sits at 10, two deep, so the rim lies on the
        // boss's own face.
        .feature("pocket", disc(6.0, 10.0, 2.0, 2.0))
        .expect("one distinct id")
        .feature("hollow", cut("recess/raised", "recess/pocket"))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 30.0,
            density: Some(0.00124),
        })
}
