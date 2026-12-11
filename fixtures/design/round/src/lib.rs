//! The fixture project's design: a plate with a round boss and a round hole, and a plain holed
//! plate beside it.
//!
//! Each part is a plate and its round features applied in order: the boss is unioned onto the
//! plate, then the hole is cut through the body that leaves. The volumes are closed forms.

use cadio_design::{Part, Placement, Rule, mm};
use cadio_model::commands::{BooleanParams, Command, CreateProfileParams, ProfileArc};

/// A circle of `radius` about the vertical line through `centre_x`, swept from `below` to
/// `above` on the xy plane.
fn disc(centre_x: f64, radius: f64, below: f64, above: f64) -> CreateProfileParams {
    CreateProfileParams {
        projections: Vec::new(),
        points: vec![[centre_x + radius, 0.0], [centre_x - radius, 0.0]],
        arcs: vec![
            ProfileArc {
                after: 0,
                through: [centre_x, radius],
            },
            ProfileArc {
                after: 1,
                through: [centre_x, -radius],
            },
        ],
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below,
        above,
        plane: Some("xy".to_owned()),
        at: 0.0,
        name: None,
    }
}

fn join(a: &str, b: &str, operation: &str) -> Command {
    Command::Boolean(BooleanParams {
        a: a.to_owned(),
        b: b.to_owned(),
        operation: operation.to_owned(),
        fuzzy_tolerance: None,
        tools: Vec::new(),
    })
}

fn plate() -> Part {
    Part::new("cover")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 2.0, 2.0))
        .expect("one distinct id")
}

/// A 60 x 40 x 4 plate with a radius-5 boss standing 3 above it and a radius-4 hole through it.
pub fn cover() -> Part {
    plate()
        .feature("boss", Command::CreateProfile(disc(20.0, 5.0, 1.0, 5.0)))
        .expect("one distinct id")
        .feature("raised", join("cover/wall", "cover/boss", "union"))
        .expect("one distinct id")
        .feature("hole", Command::CreateProfile(disc(-20.0, 4.0, 3.0, 3.0)))
        .expect("one distinct id")
        .feature("drilled", join("cover/raised", "cover/hole", "difference"))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 20.0,
            density: Some(0.00124),
        })
}

/// The same plate with a radius-4 hole drilled through it, placed beside the cover.
pub fn bracket() -> Part {
    Part::new("bracket")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 2.0, 2.0))
        .expect("one distinct id")
        .feature("hole", Command::CreateProfile(disc(0.0, 4.0, 3.0, 3.0)))
        .expect("one distinct id")
        .feature(
            "drilled",
            join("bracket/wall", "bracket/hole", "difference"),
        )
        .expect("one distinct id")
        .placed(Placement::at(mm(80.0), mm(0.0), mm(0.0)))
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 20.0,
            density: Some(0.00124),
        })
}
