//! Where a part balances, through the surface an agent and the panel both read.

use serde_json::Value;

use cadio_app::session::driver::Driver;

fn answer(driver: &mut Driver, request: &str) -> Value {
    serde_json::from_str(&driver.request(request)).expect("a response is JSON")
}

#[gpui_kit::test]
fn a_part_says_where_it_balances_and_how_it_resists_turning(_cx: &mut gpui_kit::TestAppContext) {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":1.0,"above":6.0}}"#,
    );
    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let feature = &document["result"]["features"][0];

    // A rectangle profile is centred on the origin, so only the two offsets move the balance:
    // 1 below and 6 above runs z from -1 to 6.
    let centre = feature["centroid"].as_array().expect("a centroid");
    let centre: Vec<f64> = centre
        .iter()
        .map(|v| v.as_f64().unwrap_or_default())
        .collect();
    assert!(centre[0].abs() < 1e-9, "{centre:?}");
    assert!(centre[1].abs() < 1e-9, "{centre:?}");
    assert!((centre[2] - 2.5).abs() < 1e-9, "{centre:?}");

    // 20 x 10 x 7, so 1400 of material: m(a^2 + b^2) / 12 about each axis through the centroid.
    let mass = 20.0 * 10.0 * 7.0;
    let inertia = feature["inertia"].as_array().expect("an inertia tensor");
    let about_z = inertia[2][2].as_f64().expect("a number");
    let want = mass * (20.0f64.powi(2) + 10.0f64.powi(2)) / 12.0;
    assert!(
        (about_z - want).abs() < 1e-6 * want,
        "{about_z} against {want}"
    );
}

#[gpui_kit::test]
fn a_curved_part_says_where_it_balances_and_how_far_the_chords_push_it(
    _cx: &mut gpui_kit::TestAppContext,
) {
    // This test used to assert the opposite: a cylinder had no polyhedral decomposition, so no centroid was
    // claimed. It has a *mesh*, and a curved part now answers through it — the number is real and its chord
    // error is the thing worth stating.
    let mut driver = Driver::new();
    answer(&mut driver, r#"{"id":"doc.create_cylinder","params":{}}"#);
    let document = answer(&mut driver, r#"{"id":"observe.document","params":{}}"#);
    let feature = &document["result"]["features"][0];
    assert!(feature["volume"].is_number(), "volume is still exact");
    let centre = feature["centroid"]
        .as_array()
        .expect("a cylinder has a centroid now");
    let centre: Vec<f64> = centre
        .iter()
        .map(|v| v.as_f64().unwrap_or_default())
        .collect();
    // The axis runs through the origin, so the balance is the axis's midpoint: x and y are zero by symmetry,
    // and that part of the answer is exact rather than sampled.
    assert!(centre[0].abs() < 1e-9, "{centre:?}");
    assert!(centre[1].abs() < 1e-9, "{centre:?}");
    let inertia = feature["inertia"]
        .as_array()
        .expect("and an inertia tensor");
    assert!(
        inertia[2][2].is_number(),
        "a tensor, not a refusal: {inertia:?}"
    );
}
