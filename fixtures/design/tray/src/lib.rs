//! The fixture project's design: one part with a boss and a pocket, applied in order.
//!
//! The plate comes first, the boss is unioned onto it, and the pocket is cut from the body that
//! leaves — the second statement acts on the first one's result. The pocket's depth is what the
//! wall rule measures: 16 leaves a 4 mm floor, 19 leaves 1 mm.

use cadio_design::{Part, Rule, mm};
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

pub fn tray() -> Part {
    Part::new("tray")
        .feature("wall", cadio_design::body_command(120.0, 160.0, 10.0, 10.0))
        .expect("one distinct id")
        .feature("boss", Command::CreateProfile(disc(40.0, 5.0, 7.0, 13.0)))
        .expect("one distinct id")
        .feature("raised", join("tray/wall", "tray/boss", "union"))
        .expect("one distinct id")
        .feature(
            "pocket",
            Command::CreateProfile(disc(-40.0, 6.0, 6.0, 11.0)),
        )
        .expect("one distinct id")
        .feature("cut", join("tray/raised", "tray/pocket", "difference"))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 500.0,
            density: Some(0.00124),
        })
}
