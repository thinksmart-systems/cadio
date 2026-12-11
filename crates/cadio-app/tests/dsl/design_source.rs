//! A design emitted by the typed front end replays through the application's own path.

use cadio_app::session::program::replay;
use cadio_app::session::{Registry, builtin};
use cadio_design::{Manifest, Part, emit};

#[test]
fn an_emitted_design_replays_through_the_application() {
    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("a project");
    let part = Part::new("frame")
        .feature(
            "wall",
            cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
                width: 120.0,
                height: 160.0,
                ..Default::default()
            }),
        )
        .expect("the wall");
    let document = emit(&[part], &manifest);

    let registry = Registry::new(builtin());
    let session = replay(&registry, &document).expect("the emitted program replays");

    // The program carries one record per feature, named by its qualified identity.
    assert_eq!(document.program.len(), 1);
    assert_eq!(document.program[0].id, "frame/wall");

    // The entity keeps the identity the source wrote, so the program, a check result and a
    // pick name the same thing.
    assert_eq!(session.features().len(), 1);
    assert_eq!(session.features()[0].id, "frame/wall");
    assert!(session.features()[0].body.is_some(), "the body was built");
}

/// The front end speaks the vocabulary the model owns, so one set of names serves the
/// registry, a design source and a refusal.
#[test]
fn every_command_a_design_emits_comes_from_the_model() {
    use cadio_model::commands::NAMES;

    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("a project");
    let part = Part::new("frame")
        .feature(
            "wall",
            cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
                width: 120.0,
                height: 160.0,
                ..Default::default()
            }),
        )
        .expect("the wall");
    let document = emit(&[part], &manifest);
    let registry = Registry::new(builtin());

    for record in &document.program {
        assert!(
            NAMES.contains(&record.command.as_str()),
            "`{}` is not in the model's vocabulary",
            record.command
        );
        assert!(
            registry.get(&record.command).is_some(),
            "the registry does not know `{}`",
            record.command
        );
    }
}

/// The window refuses a value in the model's own sentence: one vocabulary, one wording.
#[test]
fn the_window_refuses_in_the_models_words() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let refused = registry
        .call(
            "doc.create_body",
            serde_json::json!({"width": 20.0, "height": 20.0, "plane": "ab"}),
            &mut session,
            &ui,
        )
        .expect_err("a plane that is not one of the three");
    assert_eq!(
        refused.to_string(),
        cadio_model::commands::plane(Some("ab")).unwrap_err()
    );
}

/// A record a design source emits is one the window can replay, plane included.
#[test]
fn an_emitted_record_with_a_plane_replays_in_the_window() {
    use cadio_app::session::{Registry, builtin};
    use cadio_model::Document;

    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("a project");
    let part = Part::new("frame")
        .feature(
            "wall",
            cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
                width: 120.0,
                height: 160.0,
                below: 0.6,
                above: 0.6,
                plane: Some("xz".to_owned()),
                ..Default::default()
            }),
        )
        .expect("the wall");
    let document: Document = emit(&[part], &manifest);
    let registry = Registry::new(builtin());
    let session = cadio_app::session::program::replay(&registry, &document)
        .expect("the emitted program replays");
    assert_eq!(session.features().len(), 1);
    assert_eq!(session.features()[0].id, "frame/wall");
}

/// The window and the model refuse a dimension value in one sentence.
#[test]
fn the_window_and_the_model_agree_on_a_dimension() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "doc.create_profile",
            serde_json::json!({
                "points": [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
                "below": 1.0,
                "above": 1.0,
            }),
            &mut session,
            &ui,
        )
        .expect("a drawn outline");

    for value in [0.01, 0.0, 501.0] {
        let refused = registry
            .call(
                "doc.dimension",
                serde_json::json!({"id": "f1", "segment": 0, "kind": "length", "value": value}),
                &mut session,
                &ui,
            )
            .expect_err("outside the range");
        let model = cadio_model::commands::validate(&cadio_model::commands::Command::Dimension(
            cadio_model::commands::DimensionParams {
                id: "f1".to_owned(),
                segment: 0,
                kind: "length".to_owned(),
                value,
            },
        ))
        .unwrap_err();
        assert_eq!(refused.to_string(), model, "value {value}");
    }
}

/// The window and the model refuse a fillet radius in one sentence.
#[test]
fn the_window_and_the_model_agree_on_a_fillet_radius() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "doc.create_body",
            serde_json::json!({"width": 20.0, "height": 20.0, "below": 1.0, "above": 1.0}),
            &mut session,
            &ui,
        )
        .expect("a box");

    for radius in [-1.0, 120.0] {
        let refused = registry
            .call(
                "doc.fillet",
                serde_json::json!({"id": "f1", "radius": radius}),
                &mut session,
                &ui,
            )
            .expect_err("outside the range");
        let model = cadio_model::commands::validate(&cadio_model::commands::Command::Fillet(
            cadio_model::commands::FilletParams::new("f1", None, radius),
        ))
        .unwrap_err();
        assert_eq!(refused.to_string(), model, "radius {radius}");
    }
}
