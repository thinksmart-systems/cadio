//! A body the kernel built, seen through the same command surface a person uses.

use serde_json::{Value, json};

use cadio_app::session::driver::Driver;

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

#[gpui_kit::test]
fn creating_a_body_reports_the_geometry_the_kernel_built(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":2.0,"height":3.0,"below":4.0,"above":4.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    let feature = &response["result"];
    assert_eq!(feature["faces"], json!(6));
    assert_eq!(feature["edges"], json!(12));
    assert_eq!(feature["vertices"], json!(8));
    assert_eq!(feature["volume"].as_f64().expect("volume"), 48.0);
    assert_eq!(feature["area"].as_f64().expect("area"), 92.0);
}

#[gpui_kit::test]
fn a_body_the_kernel_built_is_drawn_from_its_own_topology(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":2.0,"height":3.0,"below":4.0,"above":4.0}}"#,
    );

    let scene = driver.session().scene();
    assert_eq!(scene.len(), 1);
    assert_eq!(scene[0].faces.len(), 6, "six face outlines");
    assert_eq!(scene[0].edges.len(), 12, "twelve edge polylines");
    for ring in &scene[0].faces {
        assert_eq!(ring.len(), 4, "a box face is a quad");
    }
}

#[gpui_kit::test]
fn the_document_says_the_geometry_came_from_the_kernel(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let before = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(
        before["result"]["source"],
        json!("empty"),
        "an empty document has no geometry; calling it fixture geometry was a lie"
    );

    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":1.0,"height":1.0,"below":1.0,"above":1.0}}"#,
    );
    let after = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(after["result"]["source"], json!("kernel"));
    assert_eq!(after["result"]["features"][0]["faces"], json!(6));
}

#[gpui_kit::test]
fn creating_a_body_is_one_undo_step(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":1.0,"height":1.0,"below":1.0,"above":1.0}}"#,
    );
    assert_eq!(driver.session().features().len(), 1);
    let undo = answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(undo["ok"], json!(true));
    assert_eq!(driver.session().features().len(), 0);
}

#[gpui_kit::test]
fn a_body_the_kernel_refuses_says_why(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    // An outline the profile check refuses: the model states the loop, and the check refuses it
    // in its own words, which is what a person reads.
    let response = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,10.0],[10.0,0.0],[0.0,10.0]],"below":1.0,"above":1.0}}"#,
    );
    assert_eq!(response["ok"], json!(false));
    let message = response["error"]["message"].as_str().expect("a message");
    assert!(message.contains("profile"), "{message}");
    assert_eq!(driver.session().features().len(), 0);
}

/// A value the model's vocabulary refuses is refused before anything is built, in the words
/// the window and a design source both quote.
#[gpui_kit::test]
fn a_value_outside_the_vocabulary_is_refused_in_the_models_words(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ = cx;
    let mut driver = Driver::new();
    let response = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":0.0,"height":1.0,"below":1.0,"above":1.0}}"#,
    );
    assert_eq!(response["ok"], json!(false));
    let message = response["error"]["message"].as_str().expect("a message");
    assert!(
        message.contains("width") && message.contains("between"),
        "{message}"
    );
    assert_eq!(driver.session().features().len(), 0);
}

#[gpui_kit::test]
fn a_cylinder_is_drawn_as_strips_and_closed_rings(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":2.0,"height":5.0}}"#,
    );

    let scene = driver.session().scene();
    assert_eq!(scene.len(), 1);
    let entity = &scene[0];
    assert_eq!(
        entity.bands.len(),
        1,
        "the wall is one band, not many pre-sampled strips"
    );
    assert_eq!(
        entity.faces.len(),
        2,
        "the two caps are the only polygons: {:?}",
        entity.faces
    );
    for ring in &entity.faces {
        assert!(ring.len() >= 3, "every ring bounds a region");
    }
    // The edges are curves now: two circles and one seam, and each knows its own shape.
    let circles = entity
        .edges
        .iter()
        .filter(|edge| matches!(edge, cadio_viewer::SceneCurve::Arc { .. }))
        .count();
    assert_eq!(circles, 2, "two circular rims: {:?}", entity.edges);
    assert!(
        entity
            .edges
            .iter()
            .any(|edge| matches!(edge, cadio_viewer::SceneCurve::Line { .. })),
        "the seam is a straight edge"
    );

    // A degenerate bounds box would make fit frame nothing.
    let bounds = driver.session().scene_bounds().expect("bounds exist");
    let span = bounds.max - bounds.min;
    assert!(span.x > 1.0 && span.y > 1.0 && span.z > 1.0, "{span:?}");
}

#[gpui_kit::test]
fn a_box_is_still_six_quads(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    let scene = driver.session().scene();
    assert_eq!(scene[0].faces.len(), 6, "a planar face stays one ring");
    for ring in &scene[0].faces {
        assert_eq!(ring.len(), 4);
    }
}

#[gpui_kit::test]
fn the_band_between_two_circles_does_not_twist(cx: &mut gpui_kit::TestAppContext) {
    // A twisted band still has the right counts and the right volume, so the only
    // thing that catches it is the geometry: every quad of a cylinder's lateral
    // face faces away from the axis, not along it.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":2.0,"height":5.0}}"#,
    );
    let scene = driver.session().scene();
    let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, 12.0);
    camera.set_named_view(cadio_viewer::NamedView::Iso);
    let viewport = cadio_viewer::Viewport::new(1000.0, 700.0);
    let mut checked = 0;
    for quads in scene[0]
        .bands
        .iter()
        .map(|band| band.quads(&camera, viewport))
    {
        for ring in quads {
            let a = ring[1] - ring[0];
            let b = ring[3] - ring[0];
            let normal = a.cross(b);
            let length = (normal.x * normal.x + normal.y * normal.y + normal.z * normal.z).sqrt();
            if length < 1e-6 {
                continue;
            }
            let axial = normal.z.abs() / length;
            assert!(
                axial < 0.5,
                "a lateral quad faces the axis instead of outward: {axial}"
            );
            checked += 1;
        }
    }
    assert!(checked > 8, "checked only {checked} quads");
}

#[gpui_kit::test]
fn a_feature_rebuilds_from_its_parameters_in_one_undo_step(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let created = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":2.0,"height":3.0,"below":1.0,"above":1.0}}"#,
    );
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    assert_eq!(created["result"]["volume"], json!(12.0));

    let changed = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.set_params","params":{{"id":{id},"params":{{"width":4.0}}}}}}"#,
            id = json!(id)
        ),
    );
    assert_eq!(changed["ok"], json!(true), "{changed}");
    assert_eq!(
        changed["result"]["volume"],
        json!(24.0),
        "the body was rebuilt from the new parameter"
    );
    let scene = driver.session().scene()[0].faces.len();
    assert_eq!(scene, 6, "a rebuilt box is still six faces");

    // One undo step takes the parameter back as well as the body.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(driver.session().features()[0].volume(), Some(12.0));
}

#[gpui_kit::test]
fn a_refused_rebuild_keeps_the_body_it_had(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let created = answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    let before = driver.session().features()[0].volume();

    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.set_params","params":{{"id":{id},"params":{{"width":0.0}}}}}}"#,
            id = json!(id)
        ),
    );
    assert_eq!(refused["ok"], json!(false));
    let message = refused["error"]["message"].as_str().expect("a message");
    assert!(
        message.contains("width") && message.contains("between"),
        "{refused}"
    );
    assert_eq!(
        driver.session().features()[0].volume(),
        before,
        "a refused edit changes nothing"
    );
}

#[gpui_kit::test]
fn a_fixture_feature_says_why_it_cannot_be_edited_by_parameters(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let created = answer(&mut driver, r#"{"id":"doc.fixture_add_body","params":{}}"#);
    let id = created["result"]["created"][0]
        .as_str()
        .expect("an id")
        .to_owned();
    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.set_params","params":{{"id":{id},"params":{{"width":2.0}}}}}}"#,
            id = json!(id)
        ),
    );
    assert_eq!(refused["ok"], json!(false));
    assert!(
        refused["error"]["message"]
            .as_str()
            .expect("a message")
            .contains("fixture"),
        "{refused}"
    );
}

#[gpui_kit::test]
fn two_bodies_sit_beside_each_other_instead_of_on_top(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":30.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":5.0,"height":20.0}}"#,
    );

    let features = driver.session().features();
    assert_eq!(features.len(), 2);
    assert!(
        features[1].placement.x > features[0].placement.x,
        "the second body is placed to the right: {:?}",
        features[1].placement
    );

    // The display honours it: the second body starts to the right of where the
    // first one ends.
    let scene = driver.session().scene();
    let span = |entity: &cadio_viewer::SceneEntity| -> (f32, f32) {
        entity
            .faces
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |(low, high), point| {
                (low.min(point.x), high.max(point.x))
            })
    };
    let (first_low, first_high) = span(&scene[0]);
    let (second_low, second_high) = span(&scene[1]);
    assert!(
        second_low > first_high,
        "the bodies are apart: [{first_low}, {first_high}] then [{second_low}, {second_high}]"
    );
}

#[gpui_kit::test]
fn a_feature_can_be_moved_and_the_move_survives_a_round_trip(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = std::env::temp_dir().join("cadio-placement.cadio");
    let path = path.to_string_lossy().into_owned();
    let mut driver = Driver::new();
    let created = answer(&mut driver, r#"{"id":"doc.create_body","params":{}}"#);
    let id = created["result"]["id"].as_str().expect("an id").to_owned();

    let moved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.place","params":{{"id":{},"x":40.0,"y":0.0,"z":0.0}}}}"#,
            json!(id)
        ),
    );
    assert_eq!(moved["ok"], json!(true), "{moved}");
    assert_eq!(moved["result"]["placement"]["x"], json!(40.0));
    assert_eq!(
        moved["result"]["volume"], created["result"]["volume"],
        "moving a body does not rebuild it"
    );

    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(driver.session().features()[0].placement.x, 40.0);
}

#[gpui_kit::test]
fn a_hole_can_be_cut_through_a_box_and_survives_a_round_trip(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = std::env::temp_dir().join("cadio-hole.cadio");
    let path = path.to_string_lossy().into_owned();
    let mut driver = Driver::new();
    let created = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":30.0,"below":5.0,"above":5.0}}"#,
    );
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    let solid_volume = created["result"]["volume"].as_f64().expect("a volume");

    let holed = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.cut_hole","params":{{"id":{},"radius":4.0}}}}"#,
            json!(id)
        ),
    );
    assert_eq!(holed["ok"], json!(true), "{holed}");
    assert_eq!(holed["result"]["faces"], json!(7));
    let removed = std::f64::consts::PI * 16.0 * 10.0;
    assert!(
        (holed["result"]["volume"].as_f64().expect("a volume") - (solid_volume - removed)).abs()
            < 1e-9
    );

    // The cut is part of the document: saving, reopening and rebuilding all keep it.
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(driver.session().features()[0].face_count(), Some(7));
    assert_eq!(
        driver.session().features()[0].volume(),
        holed["result"]["volume"].as_f64()
    );
}

#[gpui_kit::test]
fn cutting_something_that_is_not_a_box_says_so(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let mut driver = Driver::new();
    let created = answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    let refused = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.cut_hole","params":{{"id":{}}}}}"#, json!(id)),
    );
    assert_eq!(refused["ok"], json!(false));
    assert!(
        refused["error"]["message"]
            .as_str()
            .expect("a message")
            .contains("box"),
        "{refused}"
    );
}

#[gpui_kit::test]
fn a_body_can_be_turned_and_the_turn_is_shown_and_saved(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = std::env::temp_dir().join("cadio-spin.cadio");
    let path = path.to_string_lossy().into_owned();
    let mut driver = Driver::new();
    let created = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":60.0,"below":5.0,"above":5.0}}"#,
    );
    let id = created["result"]["id"].as_str().expect("an id").to_owned();

    let spans = |driver: &mut Driver| -> ((f32, f32), (f32, f32)) {
        let scene = driver.session().scene();
        let span = |axis: fn(&cadio_viewer::Vec3) -> f32| -> (f32, f32) {
            scene[0]
                .faces
                .iter()
                .flatten()
                .fold((f32::MAX, f32::MIN), |(low, high), point| {
                    (low.min(axis(point)), high.max(axis(point)))
                })
        };
        (span(|point| point.x), span(|point| point.y))
    };
    let (before_x, before_y) = spans(&mut driver);

    let turned = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.place","params":{{"id":{},"x":0.0,"y":0.0,"z":0.0,"spin":90.0}}}}"#,
            json!(id)
        ),
    );
    assert_eq!(turned["ok"], json!(true), "{turned}");
    assert_eq!(turned["result"]["placement"]["spin"], json!(90.0));
    assert_eq!(
        turned["result"]["volume"], created["result"]["volume"],
        "turning a body does not rebuild it"
    );

    // A quarter turn swaps the footprint: what was wide is now deep.
    let (after_x, after_y) = spans(&mut driver);
    let width = |(low, high): (f32, f32)| (high - low).round();
    assert_eq!(width(after_x), width(before_y), "the turn is on screen");
    assert_eq!(width(after_y), width(before_x));

    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(driver.session().features()[0].placement.spin, 90.0);
}

#[gpui_kit::test]
fn a_rod_can_be_merged_through_a_box_and_survives_a_round_trip(cx: &mut gpui_kit::TestAppContext) {
    let _ = cx;
    let path = std::env::temp_dir().join("cadio-union.cadio");
    let path = path.to_string_lossy().into_owned();
    let mut driver = Driver::new();
    let created = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":30.0,"below":5.0,"above":5.0}}"#,
    );
    let id = created["result"]["id"].as_str().expect("an id").to_owned();
    let before = created["result"]["volume"].as_f64().expect("a volume");

    let merged = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.union_rod","params":{{"id":{},"radius":4.0,"reach":7.0}}}}"#,
            json!(id)
        ),
    );
    assert_eq!(merged["ok"], json!(true), "{merged}");
    assert_eq!(merged["result"]["faces"], json!(10), "a union, not a cut");
    let added = std::f64::consts::PI * 16.0 * 14.0;
    let volume = merged["result"]["volume"].as_f64().expect("a volume");
    assert!(
        (volume - (before + added)).abs() < 1e-6,
        "the rod adds only the material outside the box: {volume}"
    );

    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    // The rod runs through the box along z, so the displayed body reaches past
    // both caps and is no wider than the box.
    let scene = driver.session().scene();
    let span = |axis: fn(&cadio_viewer::Vec3) -> f32| -> (f32, f32) {
        scene[0]
            .faces
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |(low, high), point| {
                (low.min(axis(point)), high.max(axis(point)))
            })
    };
    let (low_z, high_z) = span(|point| point.z);
    let (low_x, high_x) = span(|point| point.x);
    assert!(
        (low_z + 12.0).abs() < 0.01 && (high_z - 12.0).abs() < 0.01,
        "the rod reaches past both caps: {low_z} to {high_z}"
    );
    assert!(
        (high_x - low_x - 20.0).abs() < 0.01,
        "and no wider than the box: {low_x} to {high_x}"
    );

    let reopened = driver.session().features()[0].clone();
    assert_eq!(reopened.face_count(), Some(10), "the union rebuilds");
    let volume = reopened.volume().expect("a volume");
    assert!((volume - (before + added)).abs() < 1e-6, "{volume}");
}

#[gpui_kit::test]
fn a_wall_bounded_by_an_arc_is_drawn_only_over_that_arc(cx: &mut gpui_kit::TestAppContext) {
    // The body is a 20 x 10 rectangle whose top edge is a semicircle of radius 10, so its
    // cylindrical wall covers the half of that circle above the chord. A wall sampled over the
    // whole circle would draw a wall through the material and below the chord, which is what
    // the window showed before this test existed.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":2,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    let scene = driver.session().scene();
    let entity = &scene[0];

    // The wall is one band; its pieces are sampled for a projection, so the test asks the
    // band for them the way the frame does.
    let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, 40.0);
    camera.set_named_view(cadio_viewer::NamedView::Front);
    let viewport = cadio_viewer::Viewport::new(1000.0, 700.0);
    assert_eq!(entity.bands.len(), 1, "one wall, one band");
    let quads = entity.bands[0].quads(&camera, viewport);

    // Every piece of the band is on the arc's half of the circle, above the chord.
    let on_circle = |point: &cadio_viewer::Vec3| {
        (((point.x as f64) - 10.0).powi(2) + ((point.y as f64) - 10.0).powi(2)).sqrt() - 10.0
    };
    for ring in &quads {
        assert!(
            ring.iter().all(|point| on_circle(point).abs() < 1e-3),
            "a piece of the wall left the circle: {ring:?}"
        );
        for point in ring {
            assert!(
                point.y >= 10.0 - 1e-3,
                "the wall is above the chord, not below it: {point:?}"
            );
        }
    }
    // Half a turn of a circle at this projection: one chord per four pixels of arc.
    let near = quads.len();
    assert!(
        near >= 100,
        "the wall is drawn in its own pieces, got {near}"
    );

    // Twice the size on screen, twice the pieces.
    let mut closer = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, 20.0);
    closer.set_named_view(cadio_viewer::NamedView::Front);
    let far = entity.bands[0].quads(&closer, viewport).len();
    let ratio = far as f32 / near as f32;
    // Twice as close is twice the size on screen, but perspective is not exactly linear for a
    // rim that is not in the target plane, so the count is about twice, not exactly twice.
    assert!(
        (ratio - 2.0).abs() < 0.3,
        "the wall's pieces follow the projection: {near} then {far}"
    );
}

#[gpui_kit::test]
fn a_curved_wall_shades_across_its_pieces(cx: &mut gpui_kit::TestAppContext) {
    // The host paints filled paths, so it cannot interpolate a normal across a polygon. What
    // makes a wall read as curved is that its pieces are narrow on screen and each carries its
    // own normal: the shades step, but the steps are under a pixel wide. A flat face has one
    // shade, which is the control in the same test.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":4.0,"height":10.0}}"#,
    );
    let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, 24.0);
    camera.set_named_view(cadio_viewer::NamedView::Iso);
    let viewport = cadio_viewer::Viewport::new(1000.0, 700.0);
    let frame = cadio_viewer::Frame::build(&driver.session().scene(), &camera, viewport)
        .expect("paintable");
    let shades: Vec<i32> = frame.items[0]
        .faces
        .iter()
        .map(|face| (face.shade * 100.0).round() as i32)
        .collect();
    let mut distinct = shades.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(
        distinct.len() >= 12,
        "a curved wall shades across its pieces: {} distinct shades",
        distinct.len()
    );

    // A box: six faces, at most six shades.
    let mut boxed = Driver::new();
    answer(&mut boxed, r#"{"id":"doc.create_body","params":{}}"#);
    let frame =
        cadio_viewer::Frame::build(&boxed.session().scene(), &camera, viewport).expect("paintable");
    let mut flat: Vec<i32> = frame.items[0]
        .faces
        .iter()
        .map(|face| (face.shade * 100.0).round() as i32)
        .collect();
    flat.sort_unstable();
    flat.dedup();
    assert!(
        flat.len() <= 6,
        "a planar face stays flat: {} shades",
        flat.len()
    );
}

#[gpui_kit::test]
fn a_blend_meets_its_faces_at_edges_and_shades_smoothly(cx: &mut gpui_kit::TestAppContext) {
    // Two things at once, because they are easy to confuse: the boundary between the blend and
    // the faces it meets is a real edge and must be drawn — hiding it was wrong — while the
    // blend's own shading must not step visibly, which is a matter of how many pieces it is
    // drawn in.
    let _ = cx;
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[80,0],[80,20],[0,20]],
            "below":5.0,"above":5.0}}"#,
    );
    let before = driver.session().scene()[0].edges.len();
    answer(
        &mut driver,
        r#"{"id":"doc.fillet_top","params":{"id":"f1","segment":0,"radius":8.0}}"#,
    );
    let scene = driver.session().scene();
    assert_eq!(
        scene[0].edges.len(),
        before + 3,
        "two arcs and the tangent line are edges of the body, so they are drawn"
    );

    // A quarter turn drawn in pieces a degree apart: ninety of them, not the two dozen a chord
    // rule alone would choose.
    let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::new(40.0, 10.0, 0.0), 90.0);
    camera.set_named_view(cadio_viewer::NamedView::Iso);
    let quads = scene[0].bands[0].quads(&camera, cadio_viewer::Viewport::new(900.0, 700.0));
    assert!(
        quads.len() >= 90,
        "a quarter turn is at least ninety pieces, got {}",
        quads.len()
    );
}
