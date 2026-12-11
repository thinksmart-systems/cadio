//! The fixture project's design: a panel with two ports and a corner notch.
//!
//! One body, seven statements: the plate, then two ports and a notch, each drawn as an outline
//! and then cut from what is left.
//! The pockets are 2.5 deep in a 4 mm plate, so the floor is 1.5 mm; deepening the second one
//! leaves 1 mm and the wall rule fails. Every feature off the centre is drawn as an outline,
//! because a body command is centred on the origin.

use cadio_design::{Part, Rule, mm};
use cadio_model::commands::{BooleanParams, Command, CreateBodyParams, CreateProfileParams};

/// A rectangle of `width` by `height` about (`x`, `y`), swept from `below` to `above`.
fn rect(x: f64, y: f64, width: f64, height: f64, below: f64, above: f64) -> Command {
    let (hw, hh) = (width / 2.0, height / 2.0);
    Command::CreateProfile(CreateProfileParams {
        projections: Vec::new(),
        points: vec![
            [x - hw, y - hh],
            [x + hw, y - hh],
            [x + hw, y + hh],
            [x - hw, y + hh],
        ],
        arcs: Vec::new(),
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below,
        above,
        plane: Some("xy".to_owned()),
        at: 0.0,
        name: None,
    })
}

fn plate() -> Command {
    Command::CreateBody(CreateBodyParams {
        width: 100.0,
        height: 60.0,
        below: 2.0,
        above: 2.0,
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

pub fn panel() -> Part {
    Part::new("panel")
        .feature("plate", plate())
        .expect("one distinct id")
        // A port 2.5 deep in a 4 mm plate: the tool reaches 0.5 below the mid-plane, which
        // leaves a 1.5 mm floor, and past the top face.
        .feature("port", rect(-25.0, 0.0, 20.0, 10.0, 0.5, 3.0))
        .expect("one distinct id")
        .feature("first", cut("panel/plate", "panel/port"))
        .expect("one distinct id")
        .feature("slot", rect(25.0, 0.0, 10.0, 10.0, 0.5, 3.0))
        .expect("one distinct id")
        .feature("second", cut("panel/first", "panel/slot"))
        .expect("one distinct id")
        // A notch at the corner: it reaches past the plate's outline on both sides.
        .feature("notch", rect(50.0, 30.0, 20.0, 20.0, 3.0, 3.0))
        .expect("one distinct id")
        .feature("third", cut("panel/second", "panel/notch"))
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 40.0,
            density: Some(0.00124),
        })
}
