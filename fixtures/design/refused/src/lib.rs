//! A part whose construction the design front end does not build: an empty intersection the kernel refuses.

use cadio_design::{Part, body_command};
use cadio_model::commands::{BooleanParams, Command, CreateProfileParams};

pub fn lid() -> Part {
    Part::new("lid")
        .feature("panel", body_command(20.0, 20.0, 1.0, 1.0))
        .expect("one distinct id")
        // A disjoint pad that never meets the panel: an empty intersection is refused by the closure.
        .feature(
            "pad",
            Command::CreateProfile(CreateProfileParams {
                projections: Vec::new(),
                points: vec![[50.0, 0.0], [55.0, 0.0], [55.0, 5.0], [50.0, 5.0]],
                arcs: Vec::new(),
                dimensions: Vec::new(),
                holes: Vec::new(),
                width: 0.0,
                height: 0.0,
                below: 1.0,
                above: 1.0,
                plane: Some("xy".to_owned()),
                at: 0.0,
                name: None,
            }),
        )
        .expect("one distinct id")
        .feature(
            "join",
            Command::Boolean(BooleanParams {
                a: "lid/panel".to_owned(),
                b: "lid/pad".to_owned(),
                operation: "intersection".to_owned(),
                fuzzy_tolerance: None,
                tools: Vec::new(),
            }),
        )
        .expect("one distinct id")
}
