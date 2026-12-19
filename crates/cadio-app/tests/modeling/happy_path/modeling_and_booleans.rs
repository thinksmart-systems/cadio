use super::{answer, saved_records, scratch};
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn a_slot_is_a_record_and_measures_exactly() {
    let mut driver = Driver::new();
    let response = answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":30.0,"width":8.0,"height":10.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    assert_eq!(driver.session().features().len(), 1);

    let feature = &driver.session().features()[0];
    let body = feature.body.as_ref().expect("the slot was built");
    assert_eq!(
        body.face_count(),
        6,
        "two flats, two rounded ends, two caps"
    );
    let expected = (22.0 * 8.0 + std::f64::consts::PI * 16.0) * 10.0;
    let volume = cadio_kernel::mass::volume(body);
    assert!((volume - expected).abs() < 1e-6, "volume {volume}");

    // The saved document keeps the command, so reopening rebuilds the same slot.
    let path = scratch("slot.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("doc.create_slot"), "{text}");

    // And reopening rebuilds it from the record rather than restoring a picture.
    let reopened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    let feature = &driver.session().features()[0];
    let body = feature.body.as_ref().expect("the slot rebuilt");
    assert_eq!(body.face_count(), 6);
    let volume = cadio_kernel::mass::volume(body);
    assert!(
        (volume - expected).abs() < 1e-6,
        "volume after reopen {volume}"
    );
}

#[test]
fn the_unit_belongs_to_the_document() {
    let mut driver = Driver::new();

    // A document written in centimetres says so, to a caller and to the window.
    let made = answer(
        &mut driver,
        r#"{"id":"doc.new","params":{"discard":true,"unit":"cm"}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(observed["result"]["unit"], json!("cm"), "{observed}");

    // It travels with the file: save, start another document, reopen.
    let path = scratch("unit-centimetres.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let reopened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(observed["result"]["unit"], json!("cm"), "{observed}");

    // A unit nobody has is refused in words rather than guessed.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.new","params":{"discard":true,"unit":"furlong"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("is not a unit"), "{refused}");
}

#[test]
fn a_body_can_be_turned_about_three_axes() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":30.0,"below":5.0,"above":5.0}}"#,
    );

    // Tilted 90 degrees about x, a box twenty wide and thirty high stands thirty tall.
    let placed = answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f1","x":0,"y":0,"z":0,"spin":0,"tilt":90,"roll":0}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let placement = observed["result"]["features"][0]["placement"].clone();
    assert_eq!(placement["tilt"], json!(90.0), "{observed}");

    // The angles are what the file keeps: save, start another document, reopen.
    let path = scratch("turned-three-ways.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let placement = observed["result"]["features"][0]["placement"].clone();
    assert_eq!(placement["tilt"], json!(90.0));
    assert_eq!(placement["roll"], json!(0.0));

    // A turn past half a circle reads as its own negative, once per axis.
    let placed = answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f1","tilt":270,"roll":-450}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let placement = observed["result"]["features"][0]["placement"].clone();
    assert_eq!(placement["tilt"], json!(-90.0), "{observed}");
    assert_eq!(placement["roll"], json!(-90.0), "{observed}");
}

#[test]
fn a_fillet_that_would_exactly_meet_is_refused_by_name() {
    // A 4 mm wide body with r = 2 is a fully rounded end: the two fillets touch. The answer
    // has to be the named refusal a person can act on, not "a segment of zero length".

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":4.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let words = refused.to_string();
    assert!(words.contains("too large"), "{words}");
    assert!(words.contains("meet"), "{words}");
    assert!(!words.contains("zero length"), "{words}");

    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 6, "the refusal left the box alone");

    // A hair under the fit builds all four fillets.
    let filleted = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":1.99}}"#,
    );
    assert_eq!(filleted["ok"], json!(true), "{filleted}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 10, "four flats, four fillets, two caps");
}

#[test]
fn a_drawn_profile_becomes_a_solid_and_its_records_rebuild_it() {
    // An L: the simplest outline the command surface could not express before, because
    // there was no command for an arbitrary profile at all.
    let points = "[[0.0,0.0],[20.0,0.0],[20.0,6.0],[6.0,6.0],[6.0,12.0],[0.0,12.0]]";

    let mut drawn = Driver::new();
    let made = answer(
        &mut drawn,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{points},"below":5.0,"above":5.0}}}}"#
        ),
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let body = drawn.session().features()[0].body.clone().expect("built");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (8, 18, 12),
        "six walls and two caps, one edge per profile vertex plus the two seam rings"
    );
    // The L's area is 20x6 plus 6x6, ten deep.
    let volume = (20.0 * 6.0 + 6.0 * 6.0) * 10.0;
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9);
    let area = cadio_kernel::mass::area(&body);
    let perimeter = 20.0 + 6.0 + 14.0 + 6.0 + 6.0 + 12.0;
    assert!(
        (area - (2.0 * 156.0 + perimeter * 10.0)).abs() < 1e-9,
        "{area}"
    );

    // The record is what the part is: reading what the window saved rebuilds the same body, on
    // the same plane, with the same numbers.
    let written = saved_records(&mut drawn, "profile");
    let mut read = Driver::new();
    let ran = answer(
        &mut read,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(written)
        ),
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");
    let rebuilt = read.session().features()[0].body.clone().expect("built");
    assert_eq!(
        (
            rebuilt.face_count(),
            rebuilt.edges.len(),
            rebuilt.vertices.len()
        ),
        (8, 18, 12)
    );
    assert!((cadio_kernel::mass::volume(&rebuilt) - volume).abs() < 1e-9);
    assert!((cadio_kernel::mass::area(&rebuilt) - area).abs() < 1e-9);

    // And the outline is refused for the reason it is wrong, in the profile's own words.
    let bowtie = answer(
        &mut drawn,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[0.0,1.0],[4.0,0.0],[4.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(bowtie["ok"], json!(false), "{bowtie}");
    assert!(bowtie.to_string().contains("crosses itself"), "{bowtie}");

    let two = answer(
        &mut drawn,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[1.0,0.0]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(two["ok"], json!(false), "{two}");
    assert!(two.to_string().contains("bounds no area"), "{two}");
}

#[test]
fn a_body_of_revolution_is_built_and_turned_in_the_document() {
    let mut driver = Driver::new();

    // A ring between r = 1 and r = 3, four tall, about z.
    let made = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":1.0,"outer":3.0,"height":4.0}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 4, "two annuli, two cylinders");
    let volume = 2.0 * std::f64::consts::PI * 16.0;
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9);

    // The same part about x: the solid turns, so its extent does and its volume does not.
    let turned = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"axis":"x"}}} "#.trim(),
    );
    assert_eq!(turned["ok"], json!(true), "{turned}");
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("rebuilt");
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9);
    // The seam vertices sit on the profile, so the extent of the solid is what its rim
    // circles reach, not where its seams are.
    let mut span = [f64::MIN; 3];
    for curve in &body.curves {
        let cadio_model::CurveDef::Circle {
            centre,
            normal,
            radius,
            ..
        } = curve
        else {
            continue;
        };
        for (axis, value) in [(0, centre.x), (1, centre.y), (2, centre.z)] {
            // A circle spreads only across its own plane, so the part of its radius that
            // counts along an axis is that axis's distance from the normal.
            let along = [normal.x, normal.y, normal.z][axis];
            span[axis] = span[axis].max(value.abs() + radius * (1.0 - along * along).sqrt());
        }
    }
    assert!((span[0] - 4.0).abs() < 1e-9, "turned about x: {span:?}");
    assert!((span[1] - 3.0).abs() < 1e-9, "turned about x: {span:?}");
    assert!((span[2] - 3.0).abs() < 1e-9, "turned about x: {span:?}");

    // An inner radius of zero touches the axis and sweeps a solid cone, not a ring.
    let cone = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":0.0,"outer":3.0,"height":4.0}}"#,
    );
    assert_eq!(cone["ok"], json!(true), "{cone}");
    let cone_body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.as_ref())
        .expect("solid cone built");
    cadio_kernel::validate::validate(cone_body).expect("cone validates");
    let cone_volume = std::f64::consts::PI * 9.0 * 4.0 / 3.0;
    assert!(
        (cadio_kernel::mass::volume(cone_body) - cone_volume).abs() < 1e-9,
        "cone volume {}",
        cadio_kernel::mass::volume(cone_body)
    );

    // A solid frustum with a top radius on the axis-free side also builds cleanly.
    let frustum = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":0.0,"outer":3.0,"top":1.0,"height":4.0}}"#,
    );
    assert_eq!(frustum["ok"], json!(true), "{frustum}");
    let frustum_body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.as_ref())
        .expect("solid frustum built");
    cadio_kernel::validate::validate(frustum_body).expect("frustum validates");
    let frustum_volume = std::f64::consts::PI * 4.0 * (9.0 + 3.0 + 1.0) / 3.0;
    assert!(
        (cadio_kernel::mass::volume(frustum_body) - frustum_volume).abs() < 1e-9,
        "frustum volume {}",
        cadio_kernel::mass::volume(frustum_body)
    );

    // Crossing the axis into negative radius is still refused in words.
    let crossing = answer(
        &mut driver,
        r#"{"id":"doc.revolve","params":{"inner":-1.0,"outer":3.0,"height":4.0}}"#,
    );
    assert_eq!(crossing["ok"], json!(false), "{crossing}");
    assert!(
        crossing.to_string().contains("crosses the axis"),
        "{crossing}"
    );

    // An axis that is not x, y or z is refused by name, not read as z.
    let bad_axis = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"axis":"w"}}}"#,
    );
    assert_eq!(bad_axis["ok"], json!(false), "{bad_axis}");
    assert!(
        bad_axis
            .to_string()
            .contains("is not an axis to revolve about"),
        "{bad_axis}"
    );

    // The torus primitive builds through the document command and refuses a spindle ring.
    let made_torus = answer(
        &mut driver,
        r#"{"id":"doc.torus","params":{"major_radius":7.0,"minor_radius":2.5}}"#,
    );
    assert_eq!(made_torus["ok"], json!(true), "{made_torus}");
    let torus = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.as_ref())
        .expect("torus built");
    cadio_kernel::validate::validate(torus).expect("torus validates");
    let torus_volume = 2.0 * std::f64::consts::PI * std::f64::consts::PI * 7.0 * 2.5 * 2.5;
    assert!(
        (cadio_kernel::mass::volume(torus) - torus_volume).abs() < 1e-9,
        "torus volume {}",
        cadio_kernel::mass::volume(torus)
    );
    let torus_area = 4.0 * std::f64::consts::PI * std::f64::consts::PI * 7.0 * 2.5;
    assert!(
        (cadio_kernel::mass::area(torus) - torus_area).abs() < 1e-9,
        "torus area {}",
        cadio_kernel::mass::area(torus)
    );
    let spindle = answer(
        &mut driver,
        r#"{"id":"doc.torus","params":{"major_radius":2.0,"minor_radius":5.0}}"#,
    );
    assert_eq!(spindle["ok"], json!(false), "{spindle}");
    assert!(spindle.to_string().contains("major radius"), "{spindle}");

    // A parameter the body does not take is refused rather than merged and ignored: an
    // `axis` on a box would sit in the document doing nothing.
    let box_made = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(box_made["ok"], json!(true), "{box_made}");
    let box_id = box_made["result"]["id"].as_str().expect("an id").to_owned();
    let wrong = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.set_params","params":{{"id":"{box_id}","params":{{"axis":"z"}}}}}}"#
        ),
    );
    assert_eq!(wrong["ok"], json!(false), "{wrong}");
    assert!(wrong.to_string().contains("no parameter `axis`"), "{wrong}");
}

#[test]
fn a_fillet_refuses_a_body_swept_along_y_instead_of_rebuilding_it() {
    let mut driver = Driver::new();

    // A slot on xz is swept along y. Its side walls face ±z, so a fillet that reads "the
    // two z-facing faces" as caps would rebuild it as a rounded box and report success
    // while replacing the body. It must refuse, and the slot must be untouched.
    answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":30.0,"width":8.0,"height":10.0,"plane":"xz"}}"#,
    );
    let before = {
        let body = driver.session().features()[0].body.clone().expect("built");
        (
            body.face_count(),
            body.edges.len(),
            body.vertices.len(),
            cadio_kernel::mass::volume(&body),
        )
    };

    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let words = refused.to_string();
    assert!(
        words.contains("curved")
            || words.contains("swept along z")
            || words.contains("along the sweep"),
        "{words}"
    );

    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("still built");
    assert_eq!(before.0, body.face_count(), "the slot kept its faces");
    assert_eq!(before.1, body.edges.len(), "the slot kept its edges");
    assert_eq!(before.2, body.vertices.len(), "the slot kept its vertices");
    assert!(
        (before.3 - cadio_kernel::mass::volume(&body)).abs() < 1e-12,
        "the slot kept its volume"
    );
}

#[test]
fn a_profile_can_be_drawn_on_another_plane() {
    let mut driver = Driver::new();

    // A slot drawn on xz runs along y, so the body is one unit deep in y and its own
    // plane carries the length and the rounded ends.
    let made = answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":30.0,"width":8.0,"height":10.0,"plane":"xz"}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");

    let extent = {
        let feature = &driver.session().features()[0];
        let body = feature.body.as_ref().expect("built");
        let mut min = [f64::MAX; 3];
        let mut max = [f64::MIN; 3];
        for vertex in &body.vertices {
            for (i, value) in [vertex.point.x, vertex.point.y, vertex.point.z]
                .into_iter()
                .enumerate()
            {
                min[i] = min[i].min(value);
                max[i] = max[i].max(value);
            }
        }
        [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
    };
    // The corners span the straight part along x, the sweep runs along the plane's
    // normal (y), and the width lies across z. The rounded ends are what the volume
    // below proves: a vertex bound cannot see an arc bulge.
    assert!((extent[0] - 22.0).abs() < 1e-9, "{extent:?}");
    assert!((extent[1] - 10.0).abs() < 1e-9, "{extent:?}");
    assert!((extent[2] - 8.0).abs() < 1e-9, "{extent:?}");

    let body = driver.session().features()[0]
        .body
        .as_ref()
        .expect("built")
        .clone();
    let face_area = 22.0 * 8.0 + std::f64::consts::PI * 16.0;
    assert!(
        (cadio_kernel::mass::volume(&body) - face_area * 10.0).abs() < 1e-9,
        "{:?}",
        cadio_kernel::mass::volume(&body)
    );

    // The plane is part of the recipe, so the file rebuilds it rather than a snapshot.
    let path = scratch("slot-on-xz.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("xz"), "{text}");

    // Reopening rebuilds the body on that plane rather than restoring a snapshot: the
    // same extents, the same exact volume, and every vertex still one unit deep in y.
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let reopened = answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    let body = driver.session().features()[0]
        .body
        .as_ref()
        .expect("rebuilt")
        .clone();
    let mut deep = (f64::MAX, f64::MIN);
    for vertex in &body.vertices {
        deep.0 = deep.0.min(vertex.point.y);
        deep.1 = deep.1.max(vertex.point.y);
    }
    assert!(
        (deep.0 + 5.0).abs() < 1e-9 && (deep.1 - 5.0).abs() < 1e-9,
        "{deep:?}"
    );
    assert!(
        (cadio_kernel::mass::volume(&body) - face_area * 10.0).abs() < 1e-9,
        "the reopened body measures the same"
    );

    // A plane nobody has is refused in words.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.create_slot","params":{"length":10.0,"width":4.0,"height":2.0,"plane":"ab"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("not a plane"), "{refused}");
}

#[test]
fn several_bodies_can_be_deleted_as_one_edit() {
    let mut driver = Driver::new();
    for _ in 0..3 {
        answer(
            &mut driver,
            r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0,"below":2.0,"above":2.0}}"#,
        );
    }
    let undo_before = {
        let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
        observed["result"]["undo_depth"]
            .as_u64()
            .unwrap_or_default()
    };

    // Selecting two bodies makes the panel act on the pair, and deleting the pair is
    // one undo step - not two.
    let deleted = answer(
        &mut driver,
        r#"{"id":"doc.delete_features","params":{"ids":["f1","f3"]}}"#,
    );
    assert_eq!(deleted["ok"], json!(true), "{deleted}");
    assert_eq!(deleted["result"]["remaining"], json!(1), "{deleted}");

    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(
        observed["result"]["features"].as_array().map(|f| f.len()),
        Some(1)
    );
    let undo_after = observed["result"]["undo_depth"]
        .as_u64()
        .unwrap_or_default();
    assert_eq!(undo_after, undo_before + 1, "one edit, one undo step");

    // Undo brings both back together.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    let observed = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    assert_eq!(
        observed["result"]["features"].as_array().map(|f| f.len()),
        Some(3)
    );

    // A name that is not in the document is refused, and nothing is removed.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.delete_features","params":{"ids":["f1","nope"]}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("no feature"), "{refused}");
}

#[test]
fn a_document_remembers_how_its_window_was_arranged() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0,"below":2.0,"above":2.0}}"#,
    );
    driver.session_mut().set_layout(260.0, 340.0);

    let path = scratch("arranged.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("! layout 260 340"), "{text}");

    // Another document does not inherit it: an arrangement belongs to its document.
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    assert_eq!(driver.session().layout(), None);

    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    assert_eq!(driver.session().layout(), Some((260.0, 340.0)));

    // An unreadable layout is dropped rather than failing the document.
    let broken = scratch("broken-layout.cadio");
    let text = std::fs::read_to_string(&path)
        .expect("saved")
        .replace("! layout 260 340", "! layout wide narrow");
    std::fs::write(&broken, text).expect("written");
    // start from a clean document, so the open is not refused for unsaved work
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    let opened = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(broken)
        ),
    );
    assert_eq!(opened["ok"], json!(true), "{opened}");
    assert_eq!(driver.session().layout(), None);
}

#[test]
fn a_fillet_is_part_of_the_document_and_survives_an_edit() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );

    // The command puts a fillet on the body's vertical edges.
    let filleted = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(filleted["ok"], json!(true), "{filleted}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 10, "four flats, four fillets, two caps");
    let expected = 2000.0 - (4.0 - std::f64::consts::PI) * 4.0 * 10.0;
    assert!((cadio_kernel::mass::volume(&body) - expected).abs() < 1e-9);

    // A parameter edit keeps it: the fillet belongs to the feature.
    answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"height":20.0}}}"#,
    );
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("rebuilt");
    assert_eq!(body.face_count(), 10, "the fillet survived the edit");

    // A radius the faces cannot hold is refused in words, and the body is untouched.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":40.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(refused.to_string().contains("too large"), "{refused}");
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("still there");
    assert_eq!(body.face_count(), 10, "a refused fillet changes nothing");

    // And it is part of the saved program: reopen and the fillet is still there.
    let path = scratch("filleted.cadio");
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let text = std::fs::read_to_string(&path).expect("saved");
    assert!(text.contains("doc.fillet"), "{text}");
    answer(&mut driver, r#"{"id":"doc.new","params":{"discard":true}}"#);
    answer(
        &mut driver,
        &format!(r#"{{"id":"doc.open","params":{{"path":{}}}}}"#, json!(path)),
    );
    let body = driver.session().features()[0]
        .body
        .clone()
        .expect("rebuilt on open");
    assert_eq!(
        body.face_count(),
        10,
        "a reopened document keeps its fillet"
    );

    // Zero takes the fillet off.
    answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":0.0}}"#,
    );
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 6, "a plain box again");
}

#[test]
fn a_fillet_is_a_record_the_document_keeps() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0}}"#,
    );
    let response = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    let body = driver.session().features()[0].body.clone().expect("built");
    assert_eq!(body.face_count(), 10);
}

#[test]
fn a_fillet_can_name_the_edges_it_rounds() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0}}"#,
    );
    let response = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f1","edges":[0],"radius":2.0}}"#,
    );
    assert_eq!(response["ok"], json!(true), "{response}");
    let feature = driver.session().features()[0].clone();
    // one edge rounded: four flats, one fillet, two caps
    assert_eq!(feature.face_count(), Some(7));
    assert_eq!(
        feature
            .fillet
            .as_ref()
            .and_then(|fillet| fillet.edges.clone()),
        Some(vec![0usize]),
        "the record said which edge, and the document kept it"
    );
}

#[test]
fn two_placed_bodies_combine_and_the_sources_are_kept() {
    let mut driver = Driver::new();

    // A 4 x 2 box and a bar cut into its right side, both ten deep on xy. Both are drawn
    // outlines: a `create_body` rectangle is centred on the origin, which would put the
    // bar outside it.
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,0.5],[5.0,0.5],[5.0,1.5],[3.0,1.5]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(driver.session().features().len(), 2);

    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");

    // The result is the box with a notch: area 7 swept ten deep.
    let features = driver.session().features().to_vec();
    assert_eq!(features.len(), 3);
    let made = features.last().expect("the combined body");
    let body = made.body.as_ref().expect("built");
    assert!((cadio_kernel::mass::volume(body) - 70.0).abs() < 1e-9);
    assert_eq!(made.face_count(), Some(10), "eight walls and two caps");

    // The sources are suppressed rather than deleted: the history keeps what was combined.
    assert!(features[0].suppressed, "the box is out of the way");
    assert!(features[1].suppressed, "the bar is out of the way");
    let visible = driver
        .session()
        .features()
        .iter()
        .filter(|feature| !feature.suppressed)
        .count();
    assert_eq!(visible, 1, "one body is left in the model");

    let deleted = answer(
        &mut driver,
        r#"{"id":"doc.delete_feature","params":{"id":"f2"}}"#,
    );
    assert_eq!(deleted["ok"], false, "{deleted}");
    assert!(
        deleted["error"]["message"]
            .as_str()
            .unwrap()
            .contains("boolean `f3` uses `f2`")
    );

    // Reading the saved records builds the same body: one surface, written by the window.
    let written = saved_records(&mut driver, "combined");
    let mut read = Driver::new();
    let ran = answer(
        &mut read,
        &format!(
            r#"{{"id":"doc.load_text","params":{{"text":{}}}}}"#,
            json!(written)
        ),
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");
    let body = read
        .session()
        .features()
        .last()
        .expect("built")
        .body
        .clone();
    let body = body.expect("built");
    assert!(
        (cadio_kernel::mass::volume(&body) - 70.0).abs() < 1e-9,
        "the read records gave {:?} with {} faces",
        cadio_kernel::mass::volume(&body),
        body.face_count()
    );

    // Coincident placed operands form one copy of their shared volume.
    let mut third = Driver::new();
    for _ in 0..2 {
        answer(
            &mut third,
            r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
        );
    }
    answer(
        &mut third,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let union = answer(
        &mut third,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(union["ok"], true, "{union}");
    assert!((union["result"]["volume"].as_f64().unwrap() - 80.0).abs() < 1e-9);
}

#[test]
fn a_body_can_be_written_out_as_stl() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );

    let target = std::env::temp_dir().join(format!("cadio-export-{}.stl", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    assert_eq!(written["result"]["triangles"], json!(12), "{written}");
    assert_eq!(written["result"]["id"], json!("f1"), "{written}");

    let text = std::fs::read_to_string(&target).expect("the file is there");
    assert!(text.starts_with("solid cadio mm"), "{}", &text[..30]);
    assert_eq!(text.matches("facet normal").count(), 12);
    assert!(text.trim_end().ends_with("endsolid cadio mm"));
    let _ = std::fs::remove_file(&target);

    // A body with a hole also exports now: an annulus is bridged and clipped, so the bore
    // is cut out of the file rather than filled in.
    let holed = answer(
        &mut driver,
        r#"{"id":"doc.cut_hole","params":{"id":"f1","radius":2.0}}"#,
    );
    assert_eq!(holed["ok"], json!(true), "{holed}");
    let again = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(again["ok"], json!(true), "{again}");
    let text = std::fs::read_to_string(&target).expect("the file is there");
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert!(
        cadio_kernel::is_closed(&parsed),
        "the holed body exports closed"
    );
    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_pocket_is_a_hole_in_the_outline_not_a_refusal() {
    let mut driver = Driver::new();
    // A 10 x 10 plate, two deep, with a bar cut out of its middle: the cut leaves an
    // island, so the result is an outline with a hole.
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":1.0,"above":1.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,4.0],[7.0,4.0],[7.0,6.0],[3.0,6.0]],"below":1.0,"above":1.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");

    let feature = driver.session().features().last().cloned().expect("a body");
    let body = feature.body.as_ref().expect("built");
    let holes = body
        .shells
        .first()
        .map(|shell| {
            shell
                .faces
                .iter()
                .filter(|face| face.loops.len() > 1)
                .count()
        })
        .unwrap_or_default();
    assert_eq!(
        holes,
        2,
        "both caps carry the hole; recipe {:?} loops {:?}",
        feature.recipe.as_ref().map(|recipe| recipe.params.clone()),
        body.shells.first().map(|shell| shell
            .faces
            .iter()
            .map(|face| face.loops.len())
            .collect::<Vec<_>>())
    );
    // 100 - 8 of area, two deep.
    assert!(
        (cadio_kernel::mass::volume(body) - 184.0).abs() < 1e-9,
        "{}",
        cadio_kernel::mass::volume(body)
    );

    // And it exports: the annulus is bridged and clipped, so a pocket is now a file, not a
    // refusal.
    let target = std::env::temp_dir().join(format!("cadio-pocket-{}.stl", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    let text = std::fs::read_to_string(&target).expect("the file is there");
    let parsed = cadio_exchange::read_ascii(&text).expect("read back");
    assert!(
        cadio_kernel::is_closed(&parsed),
        "the pocket exports closed"
    );
    let exported = cadio_kernel::mesh_volume(&parsed);
    assert!(
        (exported - 184.0).abs() / 184.0 < 5e-3,
        "{exported} against the pocket's 184"
    );
    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_drawn_outline_refuses_what_makes_it_not_a_region() {
    let mut driver = Driver::new();
    let square = "[[0.0,0.0],[4.0,0.0],[4.0,4.0],[0.0,4.0]]";

    // A plane nobody has.
    let plane = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":1.0,"above":1.0,"plane":"ab"}}}}"#
        ),
    );
    assert_eq!(plane["ok"], json!(false), "{plane}");
    assert!(
        plane.to_string().contains("not a plane to draw on"),
        "{plane}"
    );

    // A depth of nothing: a body with no thickness is not a body.
    let flat = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":0.0,"above":1.0}}}}"#
        ),
    );
    assert_eq!(flat["ok"], json!(false), "{flat}");
    // The model's vocabulary refuses the value, in the words the window quotes.
    assert!(
        flat.to_string().contains("`below`") && flat.to_string().contains("between"),
        "{flat}"
    );

    // Valid orthogonal sketches can still form intersecting solids.
    answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":1.0,"above":1.0}}}}"#
        ),
    );
    answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.create_profile","params":{{"points":{square},"below":1.0,"above":1.0,"plane":"xz"}}}}"#
        ),
    );
    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let mixed = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(mixed["ok"], true, "{mixed}");
    assert!((mixed["result"]["volume"].as_f64().unwrap() - 60.0).abs() < 1e-9);
}

#[test]
fn a_combination_that_leaves_two_islands_keeps_both_shells() {
    let mut driver = Driver::new();
    // A plate cut clean through leaves two closed shells.
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":1.0,"above":1.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[-1.0,4.0],[11.0,4.0],[11.0,6.0],[-1.0,6.0]],"below":1.0,"above":1.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");

    let features = driver.session().features().to_vec();
    assert_eq!(features.len(), 3, "two sources and the live result");
    let body = features[2].body.as_ref().expect("built");
    assert_eq!(body.shells.len(), 2);
    assert!((cadio_kernel::mass::volume(body) - 160.0).abs() < 1e-7);
    cadio_kernel::validate::validate(body).expect("both pieces are valid");

    // Still one edit: one undo brings the two sources back and takes both islands away.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    let visible = driver
        .session()
        .features()
        .iter()
        .filter(|feature| !feature.suppressed)
        .count();
    assert_eq!(
        driver.session().features().len(),
        2,
        "one undo removes both islands"
    );
    assert_eq!(visible, 2, "both sources are back");
}

#[test]
fn a_drawn_outline_has_a_size_the_panel_can_edit() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[20.0,0.0],[20.0,6.0],[6.0,6.0],[6.0,12.0],[0.0,12.0]],"below":5.0,"above":5.0}}"#,
    );
    let feature = driver.session().features()[0].clone();
    let recipe = feature.recipe.as_ref().expect("a recipe");
    // The size the points span is what the recipe records, so the rows start there.
    assert_eq!(recipe.params["width"], json!(20.0));
    assert_eq!(recipe.params["height"], json!(12.0));
    let before = cadio_kernel::mass::volume(feature.body.as_ref().expect("built"));

    // Editing the width row scales the outline across, and the volume with it.
    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":40.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");
    let feature = driver.session().features()[0].clone();
    let body = feature.body.as_ref().expect("rebuilt");
    assert!(
        (cadio_kernel::mass::volume(body) - before * 2.0).abs() < 1e-6,
        "twice as wide is twice the volume: {} against {}",
        cadio_kernel::mass::volume(body),
        before * 2.0
    );
    let extent = cadio_model::Profile::polyline(&[
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(40.0, 0.0),
        cadio_model::Point2::new(40.0, 12.0),
    ])
    .expect("a triangle");
    let _ = extent;
}

#[test]
fn a_boolean_result_is_filletable_on_the_edges_a_whole_body_rounds() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,0.5],[5.0,0.5],[5.0,1.5],[3.0,1.5]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let notched = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("the notched body");

    // The notch's two corners are the ones a whole-body fillet leaves out: everything in
    // the edge list that is not in the convex list is concave by construction.
    let every = cadio_kernel::fillet::vertical_edges(&notched);
    let convex = cadio_kernel::fillet::convex_vertical_edges(&notched);
    assert_eq!(convex.len(), 6, "six convex corners");
    let concave = every
        .iter()
        .position(|id| !convex.contains(id))
        .expect("the notch has a concave corner");
    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.fillet","params":{{"id":"f3","radius":0.2,"edges":[{concave}]}}}}"#
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert!(
        refused.to_string().contains("concave"),
        "a concave corner is refused in words: {refused}"
    );

    // A whole-body fillet rounds the convex edges and leaves the notch sharp: five convex
    // corners at r = 0.2, on a plate 7 of area ten deep.
    let filleted = answer(
        &mut driver,
        r#"{"id":"doc.fillet","params":{"id":"f3","radius":0.2}}"#,
    );
    assert_eq!(filleted["ok"], json!(true), "{filleted}");
    let body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("built");
    let corner = 0.2 * 0.2 * (1.0 - std::f64::consts::FRAC_PI_4) * 10.0;
    let expected = 70.0 - 6.0 * corner;
    assert!(
        (cadio_kernel::mass::volume(&body) - expected).abs() < 1e-9,
        "{} against {expected}",
        cadio_kernel::mass::volume(&body)
    );
}

#[test]
fn a_resized_outline_is_combined_at_the_size_it_shows() {
    // The boolean consumes the evaluated outline, including the width override.
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[4.0,0.0],[4.0,2.0],[0.0,2.0]],"width":8.0,"below":5.0,"above":5.0}}"#,
    );
    let plate = driver.session().features()[0].body.clone().expect("built");
    assert!(
        (cadio_kernel::mass::volume(&plate) - 160.0).abs() < 1e-9,
        "eight wide, two tall, ten deep: {}",
        cadio_kernel::mass::volume(&plate)
    );

    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[3.0,0.5],[5.0,0.5],[5.0,1.5],[3.0,1.5]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );
    let combined = answer(
        &mut driver,
        r#"{"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("built");
    // 8 x 2 of plate less 2 x 1 of bar, ten deep: 140. The unscaled answer would be 70.
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - 140.0).abs() < 1e-9,
        "the boolean works on the size the body shows: {volume}"
    );
    assert!(
        (volume - 70.0).abs() > 1.0,
        "and not on the size the points were drawn at"
    );

    // Widen the source to 16; the tool keeps its own size and position.
    let widened = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":16.0}}}"#,
    );
    assert_eq!(widened["ok"], json!(true), "{widened}");
    let body = driver
        .session()
        .features()
        .last()
        .and_then(|feature| feature.body.clone())
        .expect("built");
    let volume = cadio_kernel::mass::volume(&body);
    assert!((volume - 300.0).abs() < 1e-9, "16 x 2 less 2 x 1: {volume}");
}
