//! The fixture project's design: an open pan, hollowed from a box to a 2 mm wall.

use cadio_design::{Part, Rule, mm};
use cadio_model::commands::{Command, ShellParams};

pub fn pan() -> Part {
    Part::new("pan")
        .feature("outer", cadio_design::body_command(80.0, 60.0, 10.0, 10.0))
        .expect("one distinct id")
        .feature(
            "hollow",
            Command::Shell(ShellParams {
                id: "pan/outer".to_owned(),
                wall: 2.0,
                open: Some("top".to_owned()),
                ..Default::default()
            }),
        )
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.9)))
        .rule(Rule::Mass {
            max_grams: 30.0,
            density: Some(0.00124),
        })
}
