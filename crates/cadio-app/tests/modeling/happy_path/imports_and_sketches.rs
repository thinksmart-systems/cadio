use super::{answer, saved_records, scratch};
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn a_reopened_document_re_reads_its_imported_file_and_refuses_a_missing_one() {
    // The recipe records the path, so replay re-reads it: delete the file and reopening the
    // document refuses, naming the path. Without the rebuild branch this test cannot pass.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let step = std::env::temp_dir().join(format!("cadio-replay-{}.step", std::process::id()));
    let document = std::env::temp_dir().join(format!("cadio-replay-{}.cadio", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    let imported = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(document.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    // Reopening while the file is there works.
    let reopened = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(document.to_string_lossy())
        ),
    );
    assert_eq!(reopened["ok"], json!(true), "{reopened}");
    assert_eq!(reopened["result"]["records"], json!(3), "{reopened}");

    // With the file gone, the same reopen refuses and names it.
    let _ = std::fs::remove_file(&step);
    let missing = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.open","params":{{"path":{}}}}}"#,
            json!(document.to_string_lossy())
        ),
    );
    assert_eq!(missing["ok"], json!(false), "{missing}");
    assert!(
        missing["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("cadio-replay-"),
        "{missing}"
    );
    let _ = std::fs::remove_file(&document);
}

#[test]
fn a_boolean_reads_the_imported_body_in_the_open_document() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let step = std::env::temp_dir().join(format!("cadio-build-{}.step", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    let imported = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(step.to_string_lossy())
        ),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    answer(
        &mut driver,
        // Offset in y so no face lies in the imported box's planes.
        r#"{"id":"doc.create_profile","params":{"points":[[5.0,4.0],[15.0,4.0],[15.0,14.0],[5.0,14.0]],"below":1.0,"above":9.0}}"#,
    );

    // The session owns the evaluated import. A live Boolean can consume it even if the
    // file becomes unavailable after import.
    let _ = std::fs::remove_file(&step);
    let union = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f2","b":"f3","operation":"union"}}"#,
    );
    assert_eq!(union["ok"], true, "{union}");
    assert!((union["result"]["volume"].as_f64().unwrap() - 3000.0).abs() < 1e-9);
}

#[test]
fn a_drawn_outline_can_bulge_into_an_arc() {
    // A 20 x 10 rectangle whose top edge is a semicircle of radius 10: the body is the
    // rectangle plus half a disc, ten deep. Every number here is a closed form, so the arc
    // is checked by mass properties rather than by looking like a curve.

    let mut driver = Driver::new();
    let made = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":2,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(made["ok"], json!(true), "{made}");
    let body = driver.session().features()[0].body.clone().expect("built");

    let area = 200.0 + std::f64::consts::PI * 100.0 * 0.5;
    let perimeter = 20.0 + 10.0 + 10.0 + std::f64::consts::PI * 10.0;
    let volume = area * 10.0;
    assert!(
        (cadio_kernel::mass::volume(&body) - volume).abs() < 1e-9,
        "volume {} against {volume}",
        cadio_kernel::mass::volume(&body)
    );
    assert!(
        (cadio_kernel::mass::area(&body) - (2.0 * area + perimeter * 10.0)).abs() < 1e-9,
        "area {} against {}",
        cadio_kernel::mass::area(&body),
        2.0 * area + perimeter * 10.0
    );
    cadio_kernel::validate::validate(&body).expect("one closed manifold");
}

#[test]
fn an_arc_that_names_no_circle_is_refused_in_words() {
    let mut driver = Driver::new();

    // Three points on one line: no circle passes through them.
    let collinear = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":0,"through":[10,0]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(
        collinear["error"]["message"],
        json!("three points on a line are a segment, not an arc"),
        "{collinear}"
    );

    // An arc whose start point is not in the outline.
    let missing = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":7,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(
        missing["error"]["message"],
        json!("an arc starts at point 7, and the outline has 4 points"),
        "{missing}"
    );
    assert!(
        driver.session().features().is_empty(),
        "a refused outline leaves no feature behind"
    );
}

#[test]
fn an_outline_record_bulges_a_segment() {
    let mut driver = Driver::new();
    let ran = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0.0,0.0],[1.6,0.0],[1.6,0.5],[0.0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");

    let body = driver.session().features()[0].body.clone().expect("built");
    // A 1.6 x 0.5 rectangle whose top edge is a semicircle of radius 0.8, ten deep.
    let area = 1.6 * 0.5 + std::f64::consts::PI * 0.8 * 0.8 * 0.5;
    assert!(
        (cadio_kernel::mass::volume(&body) - area * 10.0).abs() < 1e-9,
        "volume {} against {}",
        cadio_kernel::mass::volume(&body),
        area * 10.0
    );
    assert_eq!(
        body.face_count(),
        6,
        "three flat walls, one cylinder, two caps"
    );
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cylinder { .. })),
        "the bulged segment swept a cylinder: {:?}",
        body.surfaces
    );
    cadio_kernel::validate::validate(&body).expect("one closed manifold");

    // The arc is part of the record, so the document replays it rather than re-deriving it.
    let recorded = driver.session().program().iter().any(|record| {
        record.command == "doc.create_profile"
            && record
                .params
                .get("arcs")
                .is_some_and(|arcs| !arcs.to_string().is_empty())
    });
    assert!(recorded, "the arc is in the record, not only in the body");
    let written = saved_records(&mut driver, "bulge");
    assert!(written.contains("arcs"), "{written}");
}

#[test]
fn an_arc_through_no_point_of_the_outline_is_refused() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[20.0,0.0],[20.0,6.0],[0.0,6.0]],"below":5.0,"above":5.0}}"#,
    );
    let wrong = answer(
        &mut driver,
        r#"{"id":"doc.set_arc","params":{"id":"f1","from":[5.0,0.0],"through":[10.0,5.0],"to":[15.0,0.0]}}"#,
    );
    assert_eq!(wrong["ok"], json!(false), "{wrong}");
    assert!(
        wrong.to_string().contains("no segment from 5,0 to 15,0"),
        "the refusal names the segment it could not find: {wrong}"
    );
}

#[test]
fn an_outline_with_an_arc_is_not_stretched_unevenly() {
    // The width and height rows scale a straight outline; an arc under an uneven scale
    // would be an ellipse, which a profile of lines and arcs cannot carry. The row is
    // refused in words instead of quietly becoming something else.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"height":2.0}}}"#,
    );
    assert_eq!(
        refused["error"]["message"],
        json!(
            "an outline with an arc cannot be stretched unevenly: \
               the arc would stop being a circular arc"
        ),
        "{refused}"
    );

    // A uniform scale is a scale: both numbers together keep the arc circular.
    let scaled = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":3.2,"height":1.0}}}"#,
    );
    assert_eq!(scaled["ok"], json!(true), "{scaled}");
    let body = driver.session().features()[0].body.clone().expect("built");
    let area = 1.6 * 0.5 + std::f64::consts::PI * 0.8 * 0.8 * 0.5;
    assert!(
        (cadio_kernel::mass::volume(&body) - area * 4.0 * 10.0).abs() < 1e-9,
        "doubling both rows doubles the area and keeps the arc circular: {}",
        cadio_kernel::mass::volume(&body)
    );
}

#[test]
fn a_dimension_pulls_one_segment_and_refuses_the_second() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    let volume = |driver: &Driver| {
        let body = driver.session().features()[0].body.clone().expect("built");
        cadio_kernel::mass::volume(&body)
    };
    assert!((volume(&driver) - 2000.0).abs() < 1e-9);

    // The bottom edge becomes 30 long: its end point moves along the edge's own direction and
    // the next edge follows it, so the region is the quadrilateral (0,0) (30,0) (20,10)
    // (0,10) — area 250, not a rectangle, because one corner moved.
    let pulled = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":30.0}}"#,
    );
    assert_eq!(pulled["ok"], json!(true), "{pulled}");
    assert!(
        (volume(&driver) - 2500.0).abs() < 1e-9,
        "{}",
        volume(&driver)
    );

    // A conflicting second dimension on the same segment is refused by the constraint solver,
    // leaving the document intact.
    let again = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":40.0}}"#,
    );
    let msg = again["error"]["message"].as_str().expect("refusal message");
    assert!(
        msg.contains("dimensions on `f1` are inconsistent"),
        "{again}"
    );
    assert!(
        (volume(&driver) - 2500.0).abs() < 1e-9,
        "a refused dimension changes nothing"
    );

    // One change, one undo step: the dimension is gone with it, so the outline is the
    // rectangle it was drawn as.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert!(
        (volume(&driver) - 2000.0).abs() < 1e-9,
        "{}",
        volume(&driver)
    );
}

#[test]
fn a_radius_pulls_a_half_turn_arc_and_nothing_else() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let volume = |driver: &Driver| {
        let body = driver.session().features()[0].body.clone().expect("built");
        cadio_kernel::mass::volume(&body)
    };
    let half = 0.8 + std::f64::consts::PI * 0.8 * 0.8 * 0.5;
    assert!((volume(&driver) - half * 10.0).abs() < 1e-9);

    // Radius 1.0: both ends move out from the chord's midpoint, and the bulge follows, so
    // the arc is still a half turn.
    let pulled = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":1.0}}"#,
    );
    assert_eq!(pulled["ok"], json!(true), "{pulled}");
    // Both ends of the arc move out from the chord's midpoint, so the side edges slant to meet
    // them: the region is the trapezoid (0,0) (1.6,0) (1.8,0.5) (-0.2,0.5) plus half a disc of
    // radius 1.
    let trapezoid = 0.5 * (1.6 + 2.0) * 0.5;
    let expected = (trapezoid + std::f64::consts::PI * 0.5) * 10.0;
    assert!(
        (volume(&driver) - expected).abs() < 1e-9,
        "{} against {expected}",
        volume(&driver)
    );
    let body = driver.session().features()[0].body.clone().expect("built");
    cadio_kernel::validate::validate(&body).expect("still one closed manifold");

    // A radius on a straight segment, and a length on an arc, each say which they are.
    let line = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"radius","value":2.0}}"#,
    );
    assert_eq!(
        line["error"]["message"],
        json!("segment 0 of `f1` is a straight segment: its dimension is a length"),
        "{line}"
    );
    let arc = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"length","value":2.0}}"#,
    );
    assert_eq!(
        arc["error"]["message"],
        json!("segment 2 of `f1` is an arc: its dimension is a radius"),
        "{arc}"
    );
}

#[test]
fn a_dimension_record_pulls_the_same_segment() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[20.0,0.0],[20.0,10.0],[0.0,10.0]],"below":5.0,"above":5.0}}"#,
    );
    let ran = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":30.0}}"#,
    );
    assert_eq!(ran["ok"], json!(true), "{ran}");
    let body = driver.session().features()[0].body.clone().expect("built");
    // The same trapezoid the command draws, from the same record.
    assert!(
        (cadio_kernel::mass::volume(&body) - 2500.0).abs() < 1e-9,
        "{}",
        cadio_kernel::mass::volume(&body)
    );
}

#[test]
fn the_outline_report_says_what_the_outline_is() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":1.0}}"#,
    );
    let report = answer(&mut driver, r#"{"id":"observe.sketch","params":{}}"#);
    assert_eq!(report["ok"], json!(true), "{report}");
    let sketch = &report["result"]["sketches"][0];
    assert_eq!(sketch["id"], json!("f1"));
    assert_eq!(sketch["points"], json!(4));
    assert_eq!(sketch["arcs"][0]["after"], json!(2));
    assert_eq!(sketch["dimensions"][0]["kind"], json!("radius"));
    assert_eq!(sketch["dimensions"][0]["value"], json!(1.0));
    // The area the report carries is the one the body was built from.
    let body = driver.session().features()[0].body.clone().expect("built");
    let area = cadio_kernel::mass::volume(&body) / 10.0;
    assert!(
        (sketch["area"].as_f64().expect("a number") - area).abs() < 1e-9,
        "{} against {area}",
        sketch["area"]
    );

    // A body that is not a drawn outline is refused by name rather than reported as empty.
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let boxed = answer(
        &mut driver,
        r#"{"id":"observe.sketch","params":{"id":"f2"}}"#,
    );
    assert_eq!(
        boxed["error"]["message"],
        json!("`f2` is not a drawn outline"),
        "{boxed}"
    );
}

#[test]
fn a_radius_of_two_pulled_to_five() {
    // The case the slice names: a semicircular top of radius 2 pulled to 5. Both ends move out
    // from the chord's midpoint and the bulge follows, so the region is the trapezoid under the
    // new chord plus half a disc of radius 5.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[4,0],[4,2],[0,2]],
            "arcs":[{"after":2,"through":[2,4]}],
            "below":5.0,"above":5.0}}"#,
    );
    let before = 4.0 * 2.0 + std::f64::consts::PI * 4.0 * 0.5;
    let volume = |driver: &Driver| {
        let body = driver.session().features()[0].body.clone().expect("built");
        cadio_kernel::mass::volume(&body)
    };
    assert!((volume(&driver) - before * 10.0).abs() < 1e-9);

    let pulled = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":5.0}}"#,
    );
    assert_eq!(pulled["ok"], json!(true), "{pulled}");
    let trapezoid = 0.5 * (4.0 + 10.0) * 2.0;
    let after = trapezoid + std::f64::consts::PI * 25.0 * 0.5;
    assert!(
        (volume(&driver) - after * 10.0).abs() < 1e-9,
        "{} against {}",
        volume(&driver),
        after * 10.0
    );
    cadio_kernel::validate::validate(&driver.session().features()[0].body.clone().expect("built"))
        .expect("still one closed manifold");
}

#[test]
fn a_radius_on_an_arc_that_is_not_half_a_turn_is_refused() {
    // For any arc other than a half turn, the radius is one of three unknowns: the radius
    // cannot be pulled without also deciding where the bulge goes. The refusal names the arc.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[4,0],[4,2],[0,2]],
            "arcs":[{"after":2,"through":[3.2,2.8]}],
            "below":5.0,"above":5.0}}"#,
    );
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":5.0}}"#,
    );
    let message = refused["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        message.starts_with("a radius drives a half-turn arc, and segment 2 of `f1` turns "),
        "{message}"
    );
    assert!(message.ends_with(" degrees"), "{message}");
    println!("REFUSAL: {message}");
}

#[test]
fn a_top_edge_can_be_rounded_from_the_command_surface() {
    // The blend, through the document: a drawn prism's top edge is rounded, the volume falls by
    // the quarter cylinder, and the change is one undo step.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    let before = driver.session().features()[0].body.clone().expect("built");
    assert!((cadio_kernel::mass::volume(&before) - 2000.0).abs() < 1e-9);

    let rounded = answer(
        &mut driver,
        r#"{"id":"doc.fillet_top","params":{"id":"f1","segment":0,"radius":2.0}}"#,
    );
    assert_eq!(rounded["ok"], json!(true), "{rounded}");
    let after = driver.session().features()[0].body.clone().expect("built");
    let removed = 20.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (cadio_kernel::mass::volume(&after) - (2000.0 - removed)).abs() < 1e-9,
        "{}",
        cadio_kernel::mass::volume(&after)
    );

    // A radius the side faces cannot give is refused in the kernel's words, and the body stays.
    let refused = answer(
        &mut driver,
        r#"{"id":"doc.fillet_top","params":{"id":"f1","segment":0,"radius":40.0}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let still = driver.session().features()[0].body.clone().expect("built");
    assert!((cadio_kernel::mass::volume(&still) - (2000.0 - removed)).abs() < 1e-9);

    // One undo takes the blend away.
    answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    let back = driver.session().features()[0].body.clone().expect("built");
    assert!((cadio_kernel::mass::volume(&back) - 2000.0).abs() < 1e-9);
}

/// A change too fine for any grid the kernel builds is refused **at the window**, not answered as
/// "added nothing": the refusal is a word in the answer, which is the only thing standing between
/// a reviewer and a zero that means "I do not know".
#[test]
fn a_change_finer_than_a_cell_is_refused_by_the_comparison() {
    // Two versions of one part, a ten-millionth of a radius apart: the saved one is where the
    // comparison reads from, the open one is what it compares.
    let path = scratch("finer-than-a-cell.cadio");
    let mut saved = Driver::new();
    answer(
        &mut saved,
        r#"{"id":"doc.create_cylinder","params":{"radius":4.0,"height":10.0}}"#,
    );
    answer(
        &mut saved,
        &format!(r#"{{"id":"doc.save","params":{{"path":{}}}}}"#, json!(path)),
    );
    let mut driver = Driver::new();
    let open = answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":4.0000001,"height":10.0}}"#,
    );
    assert_eq!(open["ok"], json!(true), "{open}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(path)
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    let volumes = compared["result"]["volumes"].as_array().expect("a list");
    assert_eq!(volumes.len(), 1, "{compared}");
    let refusal = volumes[0]["refusal"].as_str().unwrap_or_default();
    assert!(
        refusal.contains("sampling"),
        "the comparison refuses a change no grid can see instead of answering zero: {compared}"
    );
    assert!(
        volumes[0]["added"].as_f64().unwrap_or_default() == 0.0,
        "and it does not dress the zero as a measurement: {compared}"
    );
}
