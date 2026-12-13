//! Geometry acceptance for sketches in the desktop workbench.
pub(super) fn assert_flush_boss(session: &cadio_app::session::Session, boss: &str) {
    let feature = session.features().iter().find(|f| f.id == boss).unwrap();
    assert_eq!(feature.placement, cadio_app::session::Placement::default());
    let body = feature.body.as_ref().unwrap();
    let volume = cadio_kernel::mass::volume(body);
    assert!(
        (volume - 320.).abs() < 1e-6,
        "expected 320 mm³, got {volume}"
    );
    let tris = cadio_kernel::tessellate(body, cadio_model::Tolerance::default()).unwrap();
    let (mut bottom, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
    for tri in tris {
        for v in [tri.a, tri.b, tri.c] {
            bottom = bottom.min(v.z);
            top = top.max(v.z);
        }
    }
    assert!(
        (bottom - 5.).abs() < 1e-6,
        "bottom is {bottom}, expected z=5"
    );
    assert!((top - 15.).abs() < 1e-6, "top is {top}, expected z=15");
}

#[cfg(feature = "nsh-workbench")]
#[test]
fn a_reference_only_edge_can_be_reopened_without_pinning_any_vertex() {
    use cadio_app::shell_nsh::state::Workbench;
    use serde_json::json;
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"below":1.,"above":1.}),
    )
    .unwrap();
    w.call("sketch.begin", json!({"plane":"xy"})).unwrap();
    w.call("sketch.project_edge", json!({"entity":"f1","edge":0}))
        .unwrap();
    for value in ["1,1", "5,1", "5,4"] {
        w.call("sketch.input", json!({"value":value})).unwrap();
    }
    w.call("sketch.close", json!({})).unwrap();
    let source = w.call("observe.rust_dsl", json!({})).unwrap().result["source"].clone();
    w.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    let feature = &w.session().features()[1];
    let recipe = &feature.recipe.as_ref().unwrap().params;
    assert_eq!(recipe["projections"][0]["vertices"], json!([null, null]));
    assert_eq!(recipe["points"], json!([[1., 1.], [5., 1.], [5., 4.]]));
    let id = feature.id.clone();
    w.call("sketch.edit", json!({"id":id})).unwrap();
    let observed = w.call("observe.sketch", json!({})).unwrap().result;
    assert_eq!(
        observed["projected_edge_links"].as_array().unwrap().len(),
        1
    );
}
