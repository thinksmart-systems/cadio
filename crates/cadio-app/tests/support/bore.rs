use cadio_app::session::driver::Driver;
use serde_json::json;

pub(super) fn cut_stock(x: f64) -> Driver {
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":24})),
        ("doc.place", json!({"id":"f2","x":x})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
    ] {
        driver.call(command, params).unwrap();
    }
    driver
}

// Pick the intended boundary on the live result. The cell order can change when the tool moves.
pub(super) fn bore_at(driver: &Driver, id: &str, x: f64) -> u64 {
    let body = driver
        .session()
        .document_feature(id)
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    let mut matches = body.shells.iter().flat_map(|s| &s.faces).filter(|face| {
        face.sense == cadio_model::Sense::Reversed
            && matches!(body.surface(face.surface),
            Some(cadio_model::SurfaceDef::Cylinder{origin,..}) if (origin.x-x).abs() < 1e-8)
    });
    let face = matches.next().expect("bore wall");
    assert!(matches.next().is_none());
    face.id.value()
}
